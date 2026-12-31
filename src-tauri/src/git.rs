//! Versionado con libgit2. El usuario ve un ÁRBOL de versiones de todo el cuaderno: volver
//! a una es un checkout, y editar parado en una versión vieja bifurca solo.
//!
//! Reglas que sostienen "nunca se pierde nada":
//! - Los cambios se detectan por el CONTENIDO real contra los blobs de HEAD, nunca por
//!   fecha y tamaño (se perdería una edición del mismo largo en el mismo segundo).
//! - Los bytes van y vienen crudos: ni filtros, ni autocrlf, ni .gitattributes de por medio.
//! - `.git/index` queda siempre igual a HEAD: Geode (isomorphic-git) versiona a partir de
//!   él, y los dos programas pueden usar el mismo cuaderno.

use crate::attachments::is_attachment_path;
use crate::fsx::{atomic_write, inside, ms_of, normalize, now_ms, relative, with_lock};
use crate::i18n::{t, tf};
use crate::search::collate;
use crate::sessions;
use crate::vault::TreeNode;
use anyhow::{Context, Result, anyhow, bail};
use git2::{
    AutotagOption, BranchType, Commit, Cred, DiffOptions, ErrorCode, FetchOptions, Index, IndexEntry, IndexTime,
    MergeFileOptions, ObjectType, Oid, Patch, PushOptions, RemoteCallbacks, Repository, RepositoryInitOptions, Signature,
    Sort,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, LazyLock, Mutex, Once};

/// Carpetas que nunca se versionan.
pub const IGNORED_TOP: [&str; 4] = [".git", ".geode", "node_modules", ".obsidian"];
const PROD: &str = "main";
const FILE_MODE: u32 = 0o100644;

/// Archivos de un árbol: ruta → (blob, modo).
pub type Files = BTreeMap<String, (Oid, u32)>;

fn ignored(path: &str) -> bool {
    IGNORED_TOP.contains(&path.split('/').next().unwrap_or_default())
}
fn is_md(path: &str) -> bool {
    path.to_lowercase().ends_with(".md")
}

pub fn open(dir: &Path) -> Result<Repository> {
    static SETUP: Once = Once::new();
    SETUP.call_once(|| unsafe {
        // El cuaderno puede estar en un disco externo o venir de otra cuenta de la PC.
        let _ = git2::opts::set_verify_owner_validation(false);
        let _ = git2::opts::set_server_connect_timeout_in_milliseconds(20_000);
        let _ = git2::opts::set_server_timeout_in_milliseconds(60_000);
    });
    Repository::open(dir).with_context(|| tf("No se pudo abrir el historial de {path}", &[("path", &dir.display().to_string())]))
}

/// Inicializa el repo si el cuaderno todavía no lo es.
pub fn ensure_repo(dir: &Path) -> Result<()> {
    if !dir.join(".git").exists() {
        Repository::init_opts(dir, RepositoryInitOptions::new().initial_head(PROD).external_template(false))?;
    }
    Ok(())
}

#[derive(Clone)]
pub struct Author {
    pub name: String,
    pub email: String,
}
impl Author {
    pub fn local() -> Self {
        let name = ["USERNAME", "USER"].iter().find_map(|v| std::env::var(v).ok()).filter(|n| !n.trim().is_empty());
        let name = name.unwrap_or_else(|| "geode".into());
        Self { email: format!("{name}@localhost"), name }
    }
    pub fn signature(&self) -> Result<Signature<'static>> {
        Ok(Signature::now(&self.name, &self.email)?)
    }
}

// ── Lectura del repo ────────────────────────────────────────────────────────

fn head_oid(repo: &Repository) -> Option<Oid> {
    repo.refname_to_id("HEAD").ok()
}
/// Rama actual (también si todavía no tiene versiones), o `None` si HEAD está suelto.
fn branch_of(repo: &Repository) -> Option<String> {
    let head = repo.find_reference("HEAD").ok()?;
    Some(head.symbolic_target()?.strip_prefix("refs/heads/")?.to_string())
}
fn branch_tip(repo: &Repository, name: &str) -> Option<Oid> {
    repo.refname_to_id(&format!("refs/heads/{name}")).ok()
}
fn branches(repo: &Repository) -> Result<Vec<String>> {
    let mut names: Vec<String> =
        repo.branches(Some(BranchType::Local))?.flatten().filter_map(|(b, _)| Some(b.name().ok()??.to_string())).collect();
    names.sort();
    Ok(names)
}
fn require_branch(repo: &Repository) -> Result<String> {
    branch_of(repo).ok_or_else(|| anyhow!(t("HEAD está en una versión anterior (detached): no hay rama para pushear")))
}

/// Índice en memoria con el árbol de `commit` (vacío si es `None`).
fn index_of(repo: &Repository, commit: Option<Oid>) -> Result<Index> {
    let mut index = Index::new()?;
    if let Some(oid) = commit {
        index.read_tree(&repo.find_commit(oid)?.tree()?)?;
    }
    Ok(index)
}
pub fn files_at(repo: &Repository, commit: Option<Oid>) -> Result<Files> {
    let index = index_of(repo, commit)?;
    let blob = |e: &IndexEntry| e.mode & 0o170000 != 0o160000; // los submódulos no son archivos
    Ok(index.iter().filter(blob).map(|e| (String::from_utf8_lossy(&e.path).into_owned(), (e.id, e.mode))).collect())
}
fn entry(path: &str, id: Oid, mode: u32) -> IndexEntry {
    let zero = IndexTime::new(0, 0);
    IndexEntry { ctime: zero, mtime: zero, dev: 0, ino: 0, mode, uid: 0, gid: 0, file_size: 0, id, flags: 0, flags_extended: 0, path: path.into() }
}
/// Deja `.git/index` igual a HEAD.
fn sync_index(repo: &Repository) -> Result<()> {
    let path = repo.path().join("index");
    let mut index = Index::open(&path).or_else(|_| {
        // Ilegible: es derivado de HEAD, se rehace.
        fs::remove_file(&path).ok();
        Index::open(&path)
    })?;
    match head_oid(repo) {
        Some(head) => index.read_tree(&repo.find_commit(head)?.tree()?)?,
        None => index.clear()?,
    }
    Ok(index.write()?)
}

fn blob_at(repo: &Repository, commit: Oid, path: &str) -> Option<Oid> {
    let tree = repo.find_commit(commit).ok()?.tree().ok()?;
    let e = tree.get_path(Path::new(path)).ok()?;
    (e.kind() == Some(ObjectType::Blob)).then(|| e.id())
}
fn text_at(repo: &Repository, commit: Oid, path: &str) -> String {
    let blob = blob_at(repo, commit, path).and_then(|id| repo.find_blob(id).ok());
    blob.map(|b| String::from_utf8_lossy(b.content()).into_owned()).unwrap_or_default()
}
fn message_of(c: &Commit) -> String {
    String::from_utf8_lossy(c.message_bytes()).into_owned()
}
fn parse(oid: &str) -> Result<Oid> {
    Ok(Oid::from_str(oid)?)
}

/// Mensaje como lo guarda isomorphic-git: sin espacios alrededor y con un salto final.
fn commit_message(m: &str) -> String {
    format!("{}\n", m.replace("\r\n", "\n").trim_matches('\n'))
}

/// Ruta en disco de un archivo del árbol. Un commit traído de afuera no puede escribir
/// fuera del cuaderno ni en las carpetas internas de git o de Geode.
fn disk_path(dir: &Path, path: &str) -> Result<PathBuf> {
    let internal = |c: &str| {
        let c = c.trim_end_matches(['.', ' ']).to_lowercase();
        c == ".git" || c.starts_with("git~") || c == ".geode"
    };
    let ok = !path.split(['/', '\\']).any(internal) && !path.contains(':');
    ok.then(|| inside(&normalize(dir), path))
        .flatten()
        .ok_or_else(|| anyhow!(tf("Ruta fuera del cuaderno: {path}", &[("path", path)])))
}

// ── Cambios pendientes ──────────────────────────────────────────────────────

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Hashed {
    size: u64,
    mtime_ms: f64,
    oid: String,
    hashed_at: i64,
}
#[derive(Serialize, Deserialize)]
struct HashFile {
    version: u32,
    entries: HashMap<String, Hashed>,
}
static HASHES: LazyLock<Mutex<HashMap<PathBuf, Arc<HashMap<String, Hashed>>>>> = LazyLock::new(Default::default);

/// Ruta → blob de lo que hay en disco, hasheando el contenido. El cache de hashes es una
/// optimización pura: una entrada se reusa solo si el archivo se escribió más de un segundo
/// antes de hashearlo (la ventana "racy" de git). Ante cualquier duda, se vuelve a leer.
fn work_files(repo: &Repository, dir: &Path) -> Result<HashMap<String, Oid>> {
    const RACY_MARGIN_MS: f64 = 1000.;
    fn collect(dir: &Path, rel: &str, out: &mut Vec<String>, gitignore: &mut bool) -> Result<()> {
        for e in fs::read_dir(dir.join(rel))? {
            let e = e?;
            let name = e.file_name().to_string_lossy().into_owned();
            if IGNORED_TOP.contains(&name.as_str()) || name.starts_with(".geode-tmp-") {
                continue;
            }
            *gitignore |= name == ".gitignore";
            let path = if rel.is_empty() { name } else { format!("{rel}/{name}") };
            let kind = e.file_type()?;
            if kind.is_dir() {
                collect(dir, &path, out, gitignore)?;
            } else if kind.is_file() {
                out.push(path);
            }
        }
        Ok(())
    }
    let (mut paths, mut gitignore) = (vec![], false);
    collect(dir, "", &mut paths, &mut gitignore)?;
    if gitignore {
        // Lo que el usuario pidió ignorar no se versiona, salvo que ya estuviera versionado.
        let head = files_at(repo, head_oid(repo))?;
        paths.retain(|p| head.contains_key(p) || !repo.is_path_ignored(p).unwrap_or(false));
    }

    let key = normalize(dir);
    let cache_path = dir.join(".geode").join("hashcache.json");
    let known = HASHES.lock().unwrap().get(&key).cloned();
    let prev = known.unwrap_or_else(|| {
        let file = fs::read(&cache_path).ok().and_then(|raw| serde_json::from_slice::<HashFile>(&raw).ok());
        Arc::new(file.filter(|f| f.version == 1).map(|f| f.entries).unwrap_or_default())
    });

    let resolve = |rel: &String| -> Result<Option<(Hashed, bool)>> {
        let abs = dir.join(rel);
        // Desapareció entre el listado y ahora: cuenta como borrado, que es lo correcto.
        let Ok(meta) = fs::metadata(&abs) else { return Ok(None) };
        let (size, mtime_ms) = (meta.len(), ms_of(meta.modified()));
        if let Some(p) = prev.get(rel)
            && p.size == size
            && p.mtime_ms == mtime_ms
            && p.hashed_at as f64 - p.mtime_ms > RACY_MARGIN_MS
        {
            return Ok(Some((p.clone(), false)));
        }
        let hashed_at = now_ms();
        let content = match fs::read(&abs) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            r => r.with_context(|| rel.clone())?,
        };
        let oid = Oid::hash_object(ObjectType::Blob, &content)?.to_string();
        Ok(Some((Hashed { size, mtime_ms, oid, hashed_at }, true)))
    };
    let cursor = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8).min(paths.len().div_ceil(16).max(1));
    let work = || -> Result<Vec<(String, Hashed, bool)>> {
        let mut out = vec![];
        while let Some(rel) = paths.get(cursor.fetch_add(1, Relaxed)) {
            if let Some((h, fresh)) = resolve(rel)? {
                out.push((rel.clone(), h, fresh));
            }
        }
        Ok(out)
    };
    let done: Vec<_> = std::thread::scope(|s| {
        let threads: Vec<_> = (0..workers).map(|_| s.spawn(work)).collect();
        threads.into_iter().map(|t| t.join().expect("hash")).collect::<Result<Vec<_>>>()
    })?;
    let done: Vec<_> = done.into_iter().flatten().collect();

    let dirty = done.iter().any(|d| d.2) || done.len() != prev.len();
    let files = done.iter().map(|(rel, h, _)| Ok((rel.clone(), parse(&h.oid)?))).collect::<Result<_>>()?;
    if dirty {
        let entries: HashMap<_, _> = done.into_iter().map(|(rel, h, _)| (rel, h)).collect();
        let file = HashFile { version: 1, entries };
        if let Ok(raw) = serde_json::to_string(&file) {
            let _ = atomic_write(&cache_path, raw); // sin cache guardado solo se re-hashea
        }
        HASHES.lock().unwrap().insert(key, Arc::new(file.entries));
    }
    Ok(files)
}

struct Change {
    path: String,
    deleted: bool,
}
fn pending(repo: &Repository, dir: &Path) -> Result<Vec<Change>> {
    let head = files_at(repo, head_oid(repo))?;
    let work = work_files(repo, dir)?;
    let mut out: Vec<Change> = work
        .iter()
        .filter(|(p, oid)| head.get(*p).map(|h| h.0) != Some(**oid))
        .map(|(p, _)| Change { path: p.clone(), deleted: false })
        .collect();
    out.extend(head.keys().filter(|p| !ignored(p) && !work.contains_key(*p)).map(|p| Change { path: p.clone(), deleted: true }));
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

/// Rutas cuyo contenido difiere entre HEAD y el disco.
pub fn changes(dir: &Path) -> Result<Vec<String>> {
    Ok(pending(&open(dir)?, dir)?.into_iter().map(|c| c.path).collect())
}

// ── Commits ─────────────────────────────────────────────────────────────────

pub fn write_commit(repo: &Repository, tree: Oid, parents: &[Oid], message: &str, author: &Signature, committer: &Signature) -> Result<Oid> {
    let parents = parents.iter().map(|p| repo.find_commit(*p)).collect::<Result<Vec<_>, _>>()?;
    let refs: Vec<_> = parents.iter().collect();
    Ok(repo.commit(None, author, committer, message, &repo.find_tree(tree)?, &refs)?)
}

/// Rama donde va el próximo commit. Parado en una versión vieja (sin rama) crea una:
/// así ese commit nunca queda suelto.
fn work_branch(repo: &Repository, dir: &Path) -> Result<String> {
    if let Some(b) = branch_of(repo) {
        return Ok(b);
    }
    let head = head_oid(repo).context("HEAD")?;
    make_branch(repo, dir, head, "")
}

fn commit_changes(repo: &Repository, dir: &Path, changes: &[Change], message: &str, author: &Author) -> Result<Oid> {
    let branch = work_branch(repo, dir)?;
    let head = head_oid(repo);
    let old = files_at(repo, head)?;
    let mut index = index_of(repo, head)?;
    // Primero los borrados: así una carpeta puede reemplazar a un archivo del mismo nombre.
    for c in changes.iter().filter(|c| c.deleted) {
        index.remove(Path::new(&c.path), 0)?;
    }
    for c in changes.iter().filter(|c| !c.deleted) {
        let blob = match fs::read(dir.join(&c.path)) {
            Ok(content) => repo.blob(&content)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue, // se borró recién: queda para la próxima
            Err(e) => return Err(e).with_context(|| c.path.clone()),
        };
        index.add(&entry(&c.path, blob, old.get(&c.path).map_or(FILE_MODE, |o| o.1)))?;
    }
    let tree = index.write_tree_to(repo)?;
    let sig = author.signature()?;
    let oid = write_commit(repo, tree, &head.into_iter().collect::<Vec<_>>(), &commit_message(message), &sig, &sig)?;
    repo.reference(&format!("refs/heads/{branch}"), oid, true, "commit")?;
    sync_index(repo)?;
    Ok(oid)
}

/// Versiona todo lo pendiente en la rama actual. `None` si no había nada.
pub fn commit(dir: &Path, message: &str) -> Result<Option<String>> {
    with_lock(dir, "geode:commit", || {
        let repo = open(dir)?;
        let changes = pending(&repo, dir)?;
        if changes.is_empty() {
            return Ok(None);
        }
        Ok(Some(commit_changes(&repo, dir, &changes, message, &Author::local())?.to_string()))
    })
}

/// Versiona SOLO `paths`; lo demás queda pendiente. `None` si ninguna cambió.
pub fn commit_paths(dir: &Path, paths: &[String], message: &str, author: Option<Author>) -> Result<Option<String>> {
    with_lock(dir, "geode:commit-paths", || {
        let repo = open(dir)?;
        let head = files_at(&repo, head_oid(&repo))?;
        let mut changes = vec![];
        for path in paths.iter().collect::<HashSet<_>>() {
            let work = fs::read(disk_path(dir, path)?).ok();
            let work = work.map(|c| Oid::hash_object(ObjectType::Blob, &c)).transpose()?;
            if work != head.get(path).map(|h| h.0) {
                changes.push(Change { path: path.clone(), deleted: work.is_none() });
            }
        }
        if changes.is_empty() {
            return Ok(None);
        }
        Ok(Some(commit_changes(&repo, dir, &changes, message, &author.unwrap_or_else(Author::local))?.to_string()))
    })
}

/// Versiona lo pendiente de una nota o carpeta. Va ANTES de borrarla. Compara sin
/// mayúsculas: en Windows son el mismo archivo, y versionar uno de más no pierde nada.
pub fn commit_under(dir: &Path, path: &str, message: &str) -> Result<Option<String>> {
    let rel = relative(&normalize(dir), &disk_path(dir, path)?).to_lowercase();
    let under = |p: &String| format!("{}/", p.to_lowercase()).starts_with(&format!("{rel}/"));
    let paths: Vec<_> = changes(dir)?.into_iter().filter(under).collect();
    if paths.is_empty() { Ok(None) } else { commit_paths(dir, &paths, message, None) }
}

/// Deja `text` en el historial de una nota sin tocarla: una versión con ese texto y
/// enseguida otra igual a la de ahora. Devuelve si hizo falta.
pub fn park(dir: &Path, path: &str, text: &str, message: &str) -> Result<bool> {
    disk_path(dir, path)?;
    commit_under(dir, path, &tf("Antes de descartar el borrador de «{name}»", &[("name", crate::links::display_name(path))]))?;
    with_lock(dir, "geode:park", || {
        let repo = open(dir)?;
        let branch = work_branch(&repo, dir)?;
        let head = head_oid(&repo).context("HEAD")?;
        let mut index = index_of(&repo, Some(head))?;
        let blob = repo.blob(text.as_bytes())?;
        if blob_at(&repo, head, path) == Some(blob) {
            return Ok(false);
        }
        index.add(&entry(path, blob, FILE_MODE))?;
        let sig = Author::local().signature()?;
        let kept = write_commit(&repo, index.write_tree_to(&repo)?, &[head], &commit_message(message), &sig, &sig)?;
        let back = tf("«{name}» sigue como estaba", &[("name", crate::links::display_name(path))]);
        let tip = write_commit(&repo, repo.find_commit(head)?.tree_id(), &[kept], &commit_message(&back), &sig, &sig)?;
        repo.reference(&format!("refs/heads/{branch}"), tip, true, "commit")?;
        sync_index(&repo)?;
        Ok(true)
    })
}

/// Trae `paths` (ya copiados al disco de `dir`) desde el cuaderno `src` CON su historial:
/// una versión acá por cada versión de allá en la que cambiaron, y encima `message`.
///
/// Cada versión traída = árbol actual de este cuaderno + esa versión de `paths`: así
/// volver a una de ellas nunca borra el resto del cuaderno. La fecha del COMMITTER es la de
/// ahora (cuándo entró), que es la que ordena el árbol.
pub fn import_paths(dir: &Path, src: &Path, paths: &[String], message: &str) -> Result<String> {
    with_lock(dir, "geode:import", || {
        let (repo, from) = (open(dir)?, open(src)?);
        let branch = work_branch(&repo, dir)?;
        let head = head_oid(&repo);
        let me = Author::local().signature()?;
        let id_of = |c: &Commit| {
            let a = c.author();
            (a.when().seconds(), String::from_utf8_lossy(a.name_bytes()).into_owned(), message_of(c).trim().to_string())
        };
        let log = |repo: &Repository, start: Option<Oid>| -> Result<Vec<Oid>> {
            let mut walk = repo.revwalk()?;
            walk.set_sorting(Sort::TOPOLOGICAL | Sort::TIME | Sort::REVERSE)?;
            if let Some(s) = start {
                walk.push(s)?;
            }
            Ok(walk.collect::<Result<_, _>>()?)
        };
        // Versiones que ya están acá (la nota va y vuelve): no se duplican.
        let mut known = HashSet::new();
        for oid in log(&repo, head)? {
            known.insert(id_of(&repo.find_commit(oid)?));
        }
        let under = |f: &str| paths.iter().any(|p| f == p || f.starts_with(&format!("{p}/")));
        let copy = |blob: Oid| -> Result<()> {
            if !repo.odb()?.exists(blob) {
                repo.blob(from.find_blob(blob)?.content())?;
            }
            Ok(())
        };

        let src_head = head_oid(&from);
        let mut seen: HashMap<Oid, Files> = HashMap::new();
        let mut last = Files::new();
        let mut tip = head;
        for oid in log(&from, src_head)? {
            let mut files = files_at(&from, Some(oid))?;
            files.retain(|f, _| under(f));
            let c = from.find_commit(oid)?;
            let same_as_parent = c.parent_ids().any(|p| seen.get(&p) == Some(&files));
            seen.insert(oid, files.clone());
            if files.is_empty() || files == last || same_as_parent {
                continue;
            }
            last = files.clone();
            if known.contains(&id_of(&c)) {
                continue;
            }
            let mut index = index_of(&repo, head)?;
            for (path, (blob, mode)) in &files {
                copy(*blob)?;
                index.add(&entry(path, *blob, *mode))?;
            }
            let tree = index.write_tree_to(&repo)?;
            let parents: Vec<_> = tip.into_iter().collect();
            tip = Some(write_commit(&repo, tree, &parents, &message_of(&c), &c.author().to_owned(), &me)?);
        }

        // Estado final, desde los archivos ya copiados.
        let mut index = index_of(&repo, head)?;
        for (path, (_, mode)) in files_at(&from, src_head)?.iter().filter(|(f, _)| under(f)) {
            index.add(&entry(path, repo.blob(&fs::read(disk_path(dir, path)?)?)?, *mode))?;
        }
        let tree = index.write_tree_to(&repo)?;
        let parents: Vec<_> = tip.into_iter().collect();
        let oid = write_commit(&repo, tree, &parents, &commit_message(message), &me, &me)?;
        // La rama se mueve recién acá, de una sola vez: si algo falló antes, no cambió nada.
        repo.reference(&format!("refs/heads/{branch}"), oid, true, "import")?;
        sync_index(&repo)?;
        Ok(oid.to_string())
    })
}

/// Oid de blob de un contenido (la "versión" de una nota para la IA).
pub fn blob_oid(content: impl AsRef<[u8]>) -> String {
    Oid::hash_object(ObjectType::Blob, content.as_ref()).map(|o| o.to_string()).unwrap_or_default()
}
pub fn head_blob_oid(dir: &Path, path: &str) -> Option<String> {
    let repo = open(dir).ok()?;
    Some(blob_at(&repo, head_oid(&repo)?, path)?.to_string())
}
pub fn has_commits(dir: &Path) -> bool {
    open(dir).is_ok_and(|r| head_oid(&r).is_some())
}

// ── Ramas ───────────────────────────────────────────────────────────────────

/// De qué rama salió cada una (`.geode/branches.json`), para integrarla a su base.
#[derive(Serialize, Deserialize, Clone)]
struct BranchMeta {
    base: String,
}
type Metas = BTreeMap<String, BranchMeta>;

fn read_meta(dir: &Path) -> Metas {
    let raw = fs::read(dir.join(".geode").join("branches.json")).ok();
    raw.and_then(|r| serde_json::from_slice(&r).ok()).unwrap_or_default()
}
fn write_meta(dir: &Path, meta: &Metas) -> Result<()> {
    atomic_write(&dir.join(".geode").join("branches.json"), serde_json::to_string_pretty(meta)?)
}

/// Nombre de ref válido a partir de texto libre: "borrador final" → "borrador-final".
fn ref_name(raw: &str) -> String {
    let mut name = raw.split_whitespace().collect::<Vec<_>>().join("-");
    name.retain(|c| !r"~^:?*[]\".contains(c) && c > ' ' && c != '\x7f');
    name = name.replace("@{", "");
    for (twice, once) in [("..", "."), ("//", "/")] {
        while name.contains(twice) {
            name = name.replace(twice, once);
        }
    }
    let name = name.trim_matches(['-', '.', '/']);
    name.strip_suffix(".lock").unwrap_or(name).to_string()
}

/// Crea la rama en `from` y la deja como actual, sin tocar los archivos.
fn make_branch(repo: &Repository, dir: &Path, from: Oid, raw: &str) -> Result<String> {
    let existing = branches(repo)?;
    let name = match ref_name(raw) {
        n if n.is_empty() => {
            let used = existing.iter().filter_map(|b| b.strip_prefix("trabajo-")?.parse::<u32>().ok()).max();
            format!("trabajo-{}", used.unwrap_or(0) + 1)
        }
        n => n,
    };
    if existing.contains(&name) {
        bail!(tf("Ya existe una rama \"{name}\"", &[("name", &name)]));
    }
    // Base: la rama que contiene ese commit; primero la actual, después main.
    let contains = |b: &String| {
        branch_tip(repo, b).is_some_and(|tip| tip == from || repo.graph_descendant_of(tip, from).unwrap_or(false))
    };
    let preferred = branch_of(repo).into_iter().chain([PROD.to_string()]).chain(existing.iter().cloned());
    let base = preferred.filter(|b| existing.contains(b)).find(contains).unwrap_or_else(|| PROD.into());

    repo.reference(&format!("refs/heads/{name}"), from, false, "branch")?;
    let mut meta = read_meta(dir);
    meta.insert(name.clone(), BranchMeta { base });
    write_meta(dir, &meta)?;
    if head_oid(repo) == Some(from) {
        repo.set_head(&format!("refs/heads/{name}"))?;
    } else {
        checkout_to(repo, dir, from, Some(&name))?;
    }
    Ok(name)
}

pub fn create_branch(dir: &Path, from: &str, name: &str) -> Result<String> {
    with_lock(dir, "geode:branch", || make_branch(&open(dir)?, dir, parse(from)?, name))
}

/// Lleva los archivos al estado de `oid` y mueve HEAD (a la rama, o suelto). Pisa lo que
/// haya en disco: quien llama versiona lo pendiente ANTES.
fn checkout_to(repo: &Repository, dir: &Path, oid: Oid, branch: Option<&str>) -> Result<()> {
    write_files(repo, dir, &files_at(repo, Some(oid))?, files_at(repo, head_oid(repo))?.keys())?;
    match branch {
        Some(b) => repo.set_head(&format!("refs/heads/{b}"))?,
        None => repo.set_head_detached(oid)?,
    }
    sync_index(repo)
}

/// Escribe `target` y borra los `tracked` que no estén en él.
fn write_files<'a>(repo: &Repository, dir: &Path, target: &Files, tracked: impl Iterator<Item = &'a String>) -> Result<()> {
    // Validar todo antes de tocar nada.
    for path in target.keys() {
        disk_path(dir, path)?;
    }
    // Primero los borrados: en Windows `nota.md` y `Nota.md` son el mismo archivo.
    let root = normalize(dir);
    for path in tracked.filter(|p| !target.contains_key(*p)) {
        let abs = disk_path(dir, path)?;
        match fs::remove_file(&abs) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e).with_context(|| path.clone()),
            _ => {}
        }
        // Carpetas que quedaron vacías (`remove_dir` no borra una con contenido).
        let mut parent = abs.parent();
        while let Some(p) = parent.filter(|p| *p != root && fs::remove_dir(p).is_ok()) {
            parent = p.parent();
        }
    }
    for (path, (blob, _)) in target {
        let abs = disk_path(dir, path)?;
        let same = fs::read(&abs).is_ok_and(|c| Oid::hash_object(ObjectType::Blob, &c).is_ok_and(|o| o == *blob));
        if !same {
            atomic_write(&abs, repo.find_blob(*blob)?.content())?;
        }
    }
    Ok(())
}

/// Va a una versión. Si es la punta de una rama se sigue en ella; si no, HEAD queda suelto
/// y la próxima edición bifurca.
pub fn checkout(dir: &Path, oid: &str) -> Result<()> {
    with_lock(dir, "geode:checkout", || {
        let (repo, oid) = (open(dir)?, parse(oid)?);
        let mut names = branches(&repo)?;
        names.sort_by_key(|b| b != PROD);
        let at_tip = names.iter().find(|b| branch_tip(&repo, b) == Some(oid));
        checkout_to(&repo, dir, oid, at_tip.map(String::as_str))
    })
}

/// Integra la rama actual a su base, en línea recta y sin commit de merge, y la cierra.
pub fn merge_branch(dir: &Path) -> Result<()> {
    with_lock(dir, "geode:merge", || {
        let repo = open(dir)?;
        let branch = branch_of(&repo).ok_or_else(|| anyhow!(t("HEAD detached: no hay rama para integrar")))?;
        let mut meta = read_meta(dir);
        let base = meta.get(&branch).map(|m| m.base.clone());
        let base = base.ok_or_else(|| anyhow!(tf("La rama \"{branch}\" no tiene una base a la cual integrar", &[("branch", &branch)])))?;
        if base == branch {
            bail!(t("La rama es su propia base"));
        }
        let base_tip = branch_tip(&repo, &base).ok_or_else(|| anyhow!(tf("La rama base \"{base}\" ya no existe", &[("base", &base)])))?;
        let tip = branch_tip(&repo, &branch).context("rama sin versiones")?;
        let common = repo.merge_base(base_tip, tip).ok();
        let mut new_tip = base_tip;
        if common == Some(base_tip) {
            new_tip = tip; // avanza sin reescribir nada
        } else if common != Some(tip) {
            // Divergieron: las versiones propias de la rama se reproducen sobre la base.
            let mut walk = repo.revwalk()?;
            walk.set_sorting(Sort::TOPOLOGICAL | Sort::REVERSE)?;
            walk.push(tip)?;
            walk.hide(base_tip)?;
            for oid in walk {
                let c = repo.find_commit(oid?)?;
                let author = c.author().to_owned();
                new_tip = write_commit(&repo, c.tree_id(), &[new_tip], &message_of(&c), &author, &author)?;
            }
        }
        repo.reference(&format!("refs/heads/{base}"), new_tip, true, "merge")?;
        checkout_to(&repo, dir, new_tip, Some(&base))?;
        repo.find_reference(&format!("refs/heads/{branch}"))?.delete()?;
        meta.remove(&branch);
        write_meta(dir, &meta)
    })
}

/// Descarta una rama. Si es la actual, primero vuelve a su base.
pub fn delete_branch(dir: &Path, name: &str) -> Result<()> {
    with_lock(dir, "geode:delete-branch", || {
        if name == PROD {
            bail!(t("No se puede borrar la rama principal (main)"));
        }
        let repo = open(dir)?;
        let mut meta = read_meta(dir);
        if branch_of(&repo).as_deref() == Some(name) {
            let base = meta.get(name).map(|m| m.base.clone()).filter(|b| branch_tip(&repo, b).is_some());
            let base = base.unwrap_or_else(|| PROD.into());
            let tip = branch_tip(&repo, &base).ok_or_else(|| anyhow!(tf("La rama base \"{base}\" ya no existe", &[("base", &base)])))?;
            checkout_to(&repo, dir, tip, Some(&base))?;
        }
        repo.find_reference(&format!("refs/heads/{name}"))?.delete()?;
        if meta.remove(name).is_some() {
            write_meta(dir, &meta)?;
        }
        Ok(())
    })
}

pub fn current_branch(dir: &Path) -> Option<String> {
    branch_of(&open(dir).ok()?)
}

// ── Árbol de versiones ──────────────────────────────────────────────────────

/// Columna de cada commit para dibujar el grafo. Van de más nuevo a más viejo, y cada
/// carril activo espera a un padre. `tips` reserva carriles (main = 0): así una rama
/// adelantada se dibuja en el suyo aunque todavía sea una línea recta.
fn assign_lanes(commits: &[(Oid, Vec<Oid>)], tips: &[Oid]) -> HashMap<Oid, usize> {
    fn put(active: &mut Vec<Option<Oid>>, at: usize, oid: Option<Oid>) {
        if at == active.len() { active.push(oid) } else { active[at] = oid }
    }
    let mut lanes = HashMap::new();
    let mut active: Vec<Option<Oid>> = vec![];
    for tip in tips {
        if !active.contains(&Some(*tip)) {
            active.push(Some(*tip));
        }
    }
    let free = |a: &Vec<Option<Oid>>| a.iter().position(Option::is_none).unwrap_or(a.len());
    for (oid, parents) in commits {
        let waiting: Vec<usize> = (0..active.len()).filter(|i| active[*i] == Some(*oid)).collect();
        let mine = waiting.first().copied().unwrap_or_else(|| free(&active));
        for i in waiting.iter().skip(1) {
            active[*i] = None;
        }
        lanes.insert(*oid, mine);
        put(&mut active, mine, parents.first().copied());
        for p in parents.iter().skip(1) {
            if !active.contains(&Some(*p)) {
                let at = free(&active);
                put(&mut active, at, Some(*p));
            }
        }
    }
    lanes
}

/// Versión, tal como la muestra la interfaz.
fn node(c: &Commit) -> Value {
    let a = c.author();
    json!({
        "oid": c.id().to_string(),
        "message": message_of(c).trim(),
        "timestamp": a.when().seconds() * 1000,
        "author": String::from_utf8_lossy(a.name_bytes()),
    })
}

/// Todas las versiones de todas las ramas.
pub fn graph(dir: &Path, pushed: Vec<String>) -> Result<Value> {
    let repo = open(dir)?;
    let meta = read_meta(dir);
    let tips: Vec<(String, Oid)> = branches(&repo)?.into_iter().filter_map(|b| Some((b.clone(), branch_tip(&repo, &b)?))).collect();

    let mut walk = repo.revwalk()?;
    // Por fecha del committer, y nunca un padre antes que su hijo.
    walk.set_sorting(Sort::TOPOLOGICAL | Sort::TIME)?;
    for (_, tip) in &tips {
        walk.push(*tip)?;
    }
    let mut order = vec![];
    for oid in walk {
        order.push((oid?, vec![]));
    }
    for (oid, parents) in &mut order {
        *parents = repo.find_commit(*oid)?.parent_ids().collect();
    }

    // Solo las puntas "hoja" reservan carril: una rama que apunta al medio de otra es una
    // marca sobre la misma línea hasta que tenga versiones propias.
    let time = |oid: Oid| repo.find_commit(oid).map_or(0, |c| c.author().when().seconds());
    let inner = |tip: Oid| tips.iter().any(|(_, o)| *o != tip && repo.graph_descendant_of(*o, tip).unwrap_or(false));
    let mut leaves: Vec<Oid> = tips.iter().filter(|(b, tip)| b != PROD && !inner(*tip)).map(|b| b.1).collect();
    leaves.sort_by_key(|o| std::cmp::Reverse(time(*o)));
    let seeds: Vec<Oid> = tips.iter().filter(|b| b.0 == PROD).map(|b| b.1).chain(leaves).collect();
    let lanes = assign_lanes(&order, &seeds);

    let mut commits = vec![];
    for (oid, parents) in &order {
        let mut n = node(&repo.find_commit(*oid)?);
        n["parents"] = parents.iter().map(Oid::to_string).collect();
        n["lane"] = lanes[oid].into();
        commits.push(n);
    }
    let head = head_oid(&repo);
    let mut line: Vec<String> = vec![];
    if let Some(head) = head {
        let mut walk = repo.revwalk()?;
        walk.push(head)?;
        for oid in walk {
            line.push(oid?.to_string());
        }
    }
    let mut tags = vec![];
    repo.tag_foreach(|oid, name| {
        let name = String::from_utf8_lossy(name).trim_start_matches("refs/tags/").to_string();
        let target = repo.find_object(oid, None).and_then(|o| o.peel_to_commit()).map_or(oid, |c| c.id());
        tags.push(json!({"name": name, "oid": target.to_string()}));
        true
    })?;
    let branch_nodes: Vec<Value> = tips
        .iter()
        .map(|(name, tip)| {
            let mut b = json!({"name": name, "tip": tip.to_string()});
            if let Some(m) = meta.get(name) {
                b["base"] = m.base.clone().into();
            }
            b
        })
        .collect();
    Ok(json!({
        "commits": commits,
        "branches": branch_nodes,
        "tags": tags,
        "head": {"oid": head.map(|h| h.to_string()), "branch": branch_of(&repo)},
        "onCurrentLine": line,
        "pushed": pushed,
    }))
}

pub fn add_tag(dir: &Path, oid: &str, raw: &str) -> Result<String> {
    let name = ref_name(raw);
    if name.is_empty() {
        bail!(t("Nombre de etiqueta inválido"));
    }
    let full = format!("refs/tags/{name}");
    match open(dir)?.reference(&full, parse(oid)?, false, "tag") {
        Err(e) if e.code() == ErrorCode::Exists => bail!(tf("Ya existe una etiqueta \"{name}\"", &[("name", &name)])),
        r => r?,
    };
    Ok(name)
}
pub fn remove_tag(dir: &Path, name: &str) -> Result<()> {
    Ok(open(dir)?.find_reference(&format!("refs/tags/{name}"))?.delete()?)
}

// ── Nube ────────────────────────────────────────────────────────────────────

/// Remoto `origin` de ESTE cuaderno: es la única fuente del destino de un respaldo.
pub fn get_remote(dir: &Path) -> Option<String> {
    open(dir).ok()?.find_remote("origin").ok()?.url().map(String::from)
}
pub fn set_remote(dir: &Path, url: &str) -> Result<()> {
    let repo = open(dir)?;
    if repo.find_remote("origin").is_ok() {
        repo.remote_delete("origin")?;
    }
    if !url.is_empty() {
        repo.remote("origin", url)?;
    }
    Ok(())
}

/// Versiones de la rama actual que todavía no subieron.
pub fn ahead_count(dir: &Path, since: Option<&str>) -> usize {
    let count = || -> Result<usize> {
        let repo = open(dir)?;
        let tip = branch_of(&repo).and_then(|b| branch_tip(&repo, &b)).context("sin versiones")?;
        let mut walk = repo.revwalk()?;
        walk.push(tip)?;
        if let Some(oid) = since.and_then(|s| parse(s).ok()).filter(|o| repo.find_commit(*o).is_ok()) {
            walk.hide(oid)?;
        }
        Ok(walk.count())
    };
    count().unwrap_or(0)
}

fn callbacks<'a>(token: &'a str) -> RemoteCallbacks<'a> {
    let mut cb = RemoteCallbacks::new();
    let mut asked = false;
    cb.credentials(move |_, _, _| {
        // Que la vuelva a pedir es que no la aceptó.
        if std::mem::replace(&mut asked, true) || token.is_empty() {
            return Err(git2::Error::new(ErrorCode::Auth, git2::ErrorClass::Http, "401 authentication failed"));
        }
        Cred::userpass_plaintext("x-access-token", token)
    });
    cb
}

/// Sube una ref. Falla si la nube la rechaza.
pub fn push_ref(repo: &Repository, url: &str, token: &str, refspec: &str) -> Result<()> {
    let mut rejected = None;
    {
        let mut cb = callbacks(token);
        cb.push_update_reference(|_, status| {
            rejected = status.map(String::from);
            Ok(())
        });
        let mut opts = PushOptions::new();
        opts.remote_callbacks(cb);
        repo.remote_anonymous(url)?.push(&[refspec], Some(&mut opts))?;
    }
    if let Some(reason) = rejected {
        bail!("push rejected: {reason}");
    }
    Ok(())
}

/// Sube la rama actual. Devuelve la rama y lo que subió.
pub fn push(dir: &Path, url: &str, token: &str) -> Result<(String, String)> {
    let repo = open(dir)?;
    let branch = require_branch(&repo)?;
    let tip = branch_tip(&repo, &branch).context("rama sin versiones")?;
    // Se anota `tip` y no "la rama": si justo se guardó otra versión, no se la da por subida.
    push_ref(&repo, url, token, &format!("refs/heads/{branch}:refs/heads/{branch}"))?;
    repo.reference(&format!("refs/remotes/origin/{branch}"), tip, true, "push")?;
    Ok((branch, tip.to_string()))
}

#[derive(Clone, Debug, Default)]
pub struct Synced {
    pub branch: String,
    pub oid: String,
    /// Cambiaron archivos en disco: la interfaz tiene que recargar.
    pub pulled: bool,
    pub cloud_copies: Vec<String>,
}

/// Trae lo que haya en la nube, lo integra y recién después sube.
pub fn sync(dir: &Path, url: &str, token: &str) -> Result<Synced> {
    // De a una por cuaderno: el respaldo automático, el botón y volver a la ventana coinciden.
    static RUNNING: LazyLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = LazyLock::new(Default::default);
    let gate = RUNNING.lock().unwrap().entry(normalize(dir)).or_default().clone();
    let _one = gate.lock().unwrap_or_else(|e| e.into_inner());

    let branch = require_branch(&open(dir)?)?;
    // El candado del cuaderno se toma solo para integrar, no mientras hay red.
    let (pulled, cloud_copies) = match fetch_tip(dir, url, &branch, token)? {
        Some(tip) => with_lock(dir, "geode:sync", || integrate_remote(dir, &branch, tip))?,
        None => (false, vec![]),
    };
    let (branch, oid) = push(dir, url, token)?;
    // Después de las notas: en un repositorio vacío, la primera rama que sube es la principal.
    if sessions::cloud(dir)
        && let Err(e) = sessions::sync(dir, url, token)
    {
        eprintln!("[respaldo] las conversaciones no se pudieron subir: {e}");
    }
    Ok(Synced { branch, oid, pulled, cloud_copies })
}

/// Punta de `branch` en la nube, o `None` si allá todavía no existe.
pub fn fetch_tip(dir: &Path, url: &str, branch: &str, token: &str) -> Result<Option<Oid>> {
    let repo = open(dir)?;
    let mut remote = repo.remote_anonymous(url)?;
    let local = format!("refs/remotes/origin/{branch}");
    // Se borra antes de traer: si después no está, es que en la nube no existe. (Preguntarle
    // la lista de ramas a un repositorio vacío rompe en git2 0.20: puntero nulo.)
    if let Ok(mut old) = repo.find_reference(&local) {
        old.delete()?;
    }
    let mut opts = FetchOptions::new();
    opts.remote_callbacks(callbacks(token)).download_tags(AutotagOption::None);
    remote.fetch(&[format!("+refs/heads/{branch}:{local}")], Some(&mut opts), None)?;
    Ok(repo.refname_to_id(&local).ok())
}

/// Integra `remote_tip` en la rama. Si una nota cambió en los dos lados en el MISMO lugar,
/// queda la versión local y la de la nube va entera al lado ("(versión de la nube)").
fn integrate_remote(dir: &Path, branch: &str, remote_tip: Oid) -> Result<(bool, Vec<String>)> {
    let repo = open(dir)?;
    let tip = || branch_tip(&repo, branch);
    let up_to_date = |local: Oid| local == remote_tip || repo.graph_descendant_of(local, remote_tip).unwrap_or(false);
    if tip().is_some_and(up_to_date) {
        return Ok((false, vec![]));
    }
    // Nada sin versionar puede perderse al traer lo de la nube.
    commit(dir, &t("Cambios antes de sincronizar"))?;
    let Some(local) = tip() else {
        // Cuaderno sin versiones propias: pasa a ser el de la nube.
        repo.reference(&format!("refs/heads/{branch}"), remote_tip, true, "sync")?;
        write_files(&repo, dir, &files_at(&repo, Some(remote_tip))?, [].iter())?;
        sync_index(&repo)?;
        return Ok((true, vec![]));
    };
    let base = repo.merge_base(local, remote_tip).ok();
    let (new_tip, copies) = if base == Some(local) { (remote_tip, vec![]) } else { merge_remote(&repo, base, local, remote_tip)? };
    write_files(&repo, dir, &files_at(&repo, Some(new_tip))?, files_at(&repo, Some(local))?.keys())?;
    repo.reference(&format!("refs/heads/{branch}"), new_tip, true, "sync")?;
    sync_index(&repo)?;

    let mut written = vec![];
    for (path, blob) in copies {
        let copy = cloud_copy_path(dir, &path);
        atomic_write(&disk_path(dir, &copy)?, repo.find_blob(blob)?.content())?;
        written.push(copy);
    }
    if !written.is_empty() {
        let message = match written.len() {
            1 => t("Versión de la nube de una nota en conflicto"),
            n => tf("Versiones de la nube de {n} notas en conflicto", &[("n", &n.to_string())]),
        };
        commit(dir, &message)?;
    }
    Ok((true, written))
}

/// Merge de tres puntas archivo por archivo. Devuelve el commit y qué blobs de la nube
/// hay que guardar al lado de su nota.
fn merge_remote(repo: &Repository, base: Option<Oid>, local: Oid, remote: Oid) -> Result<(Oid, Vec<(String, Oid)>)> {
    let (old, ours, theirs) = (files_at(repo, base)?, files_at(repo, Some(local))?, files_at(repo, Some(remote))?);
    let mut index = index_of(repo, Some(local))?;
    let mut copies = vec![];
    for path in ours.keys().chain(theirs.keys()).collect::<HashSet<_>>() {
        let (b, o, r) = (old.get(path), ours.get(path), theirs.get(path));
        if o == r || r == b {
            continue; // allá no cambió: queda lo de acá
        }
        match (o, r) {
            (_, Some(r)) if o == b => index.add(&entry(path, r.0, r.1))?,
            (Some(_), None) if o == b => index.remove(Path::new(path), 0)?,
            // Borrada de un lado y editada del otro: gana la que existe. Nada se pierde.
            (None, Some(r)) => index.add(&entry(path, r.0, r.1))?,
            (Some(_), None) => {}
            (Some(o), Some(r)) => {
                let (mine, cloud) = (repo.find_blob(o.0)?, repo.find_blob(r.0)?);
                if is_attachment_path(path) || mine.content().contains(&0) || cloud.content().contains(&0) {
                    copies.push((path.clone(), r.0));
                    continue;
                }
                let ancestor = entry(path, b.map_or_else(|| repo.blob(b""), |b| Ok(b.0))?, FILE_MODE);
                let (a, c) = (entry(path, o.0, FILE_MODE), entry(path, r.0, FILE_MODE));
                let clean = repo.merge_file_from_index(&ancestor, &a, &c, None)?;
                let merged = if clean.is_automergeable() {
                    repo.blob(clean.content())?
                } else {
                    copies.push((path.clone(), r.0));
                    let mut opts = MergeFileOptions::new();
                    opts.favor(git2::FileFavor::Ours);
                    repo.blob(repo.merge_file_from_index(&ancestor, &a, &c, Some(&mut opts))?.content())?
                };
                index.add(&entry(path, merged, o.1))?;
            }
            (None, None) => {}
        }
    }
    // Un archivo de un lado y una carpeta con el mismo nombre del otro no pueden convivir:
    // queda lo local, y lo de la nube sigue entero en el historial.
    let paths: HashSet<String> = index.iter().map(|e| String::from_utf8_lossy(&e.path).into_owned()).collect();
    let clash = paths.iter().any(|p| p.match_indices('/').any(|(i, _)| paths.contains(&p[..i])));
    let lost_local = ours.keys().any(|p| !paths.contains(p) && theirs.contains_key(p));
    let tree = if clash || lost_local {
        copies.clear();
        repo.find_commit(local)?.tree_id()
    } else {
        index.write_tree_to(repo)?
    };
    copies.sort();
    let sig = Author::local().signature()?;
    let message = commit_message(&t("Integrar cambios de la nube"));
    Ok((write_commit(repo, tree, &[local, remote], &message, &sig, &sig)?, copies))
}

/// De dónde salió una copia "(versión de la nube)": la nota antes de separarse y cuándo
/// se editó de cada lado. Vacío si el historial no lo dice (copia hecha a mano).
pub fn cloud_origin(dir: &Path, note: &str, copy: &str) -> Result<Value> {
    let repo = open(dir)?;
    let none = json!({"base": null, "mine": null, "theirs": null});
    let versions = versions_from(&repo, head_oid(&repo).into_iter().collect(), copy)?;
    let Some(first) = versions.first().and_then(|v| v["oid"].as_str()) else { return Ok(none) };
    let Some(merge) = repo.find_commit(parse(first)?)?.parents().next() else { return Ok(none) };
    let (Ok(local), Ok(remote)) = (merge.parent_id(0), merge.parent_id(1)) else { return Ok(none) };
    let base = repo.merge_base(local, remote).ok().filter(|b| blob_at(&repo, *b, note).is_some());
    let edited = |tip| Ok::<_, anyhow::Error>(versions_from(&repo, vec![tip], note)?.last().map(|v| v["timestamp"].clone()));
    Ok(json!({"base": base.map(|b| text_at(&repo, b, note)), "mine": edited(local)?, "theirs": edited(remote)?}))
}

/// "carpeta/nota.md" → "carpeta/nota (versión de la nube).md", numerada si ya existe.
fn cloud_copy_path(dir: &Path, path: &str) -> String {
    let name_at = path.rfind('/').map_or(0, |i| i + 1);
    let dot = path[name_at..].rfind('.').map_or(path.len(), |i| name_at + i);
    let (stem, ext) = path.split_at(dot);
    let suffix = t("versión de la nube");
    let mut candidate = format!("{stem} ({suffix}){ext}");
    for n in 2.. {
        if !dir.join(&candidate).exists() {
            break;
        }
        candidate = format!("{stem} ({suffix} {n}){ext}");
    }
    candidate
}

/// Clona en `dir` (vacía) con todas las versiones.
pub fn clone(dir: &Path, url: &str, token: &str) -> Result<()> {
    ensure_repo(dir)?;
    let repo = open(dir)?;
    let mut remote = repo.remote("origin", url)?;
    let default = {
        let conn = remote.connect_auth(git2::Direction::Fetch, Some(callbacks(token)), None)?;
        conn.default_branch().ok().and_then(|b| b.as_str().map(String::from))
    };
    let mut opts = FetchOptions::new();
    opts.remote_callbacks(callbacks(token)).download_tags(AutotagOption::All);
    remote.fetch(&["+refs/heads/*:refs/remotes/origin/*"], Some(&mut opts), None)?;
    let Some(branch) = default.as_deref().and_then(|d| d.strip_prefix("refs/heads/")) else {
        return Ok(()); // repositorio vacío
    };
    let tip = repo.refname_to_id(&format!("refs/remotes/origin/{branch}"))?;
    write_files(&repo, dir, &files_at(&repo, Some(tip))?, [].iter())?;
    repo.reference(&format!("refs/heads/{branch}"), tip, true, "clone")?;
    repo.set_head(&format!("refs/heads/{branch}"))?;
    sync_index(&repo)
}

// ── Versiones anteriores ────────────────────────────────────────────────────

pub fn read_bytes_at(dir: &Path, oid: &str, path: &str) -> Result<Option<Vec<u8>>> {
    let repo = open(dir)?;
    let commit = repo.find_commit(parse(oid)?)?.id();
    blob_at(&repo, commit, path).map(|b| Ok(repo.find_blob(b)?.content().to_vec())).transpose()
}
/// `None` si la nota no existía en esa versión.
pub fn read_at(dir: &Path, oid: &str, path: &str) -> Result<Option<String>> {
    Ok(read_bytes_at(dir, oid, path)?.map(|b| {
        let text = String::from_utf8_lossy(&b).into_owned();
        text.strip_prefix('\u{feff}').map(String::from).unwrap_or(text)
    }))
}

/// Árbol de notas y adjuntos de una versión, con la misma forma que `vault::tree`.
pub fn tree_at(dir: &Path, oid: &str) -> Result<Vec<TreeNode>> {
    fn insert(nodes: &mut Vec<TreeNode>, prefix: &str, rest: &str) {
        let join = |name: &str| if prefix.is_empty() { name.to_string() } else { format!("{prefix}/{name}") };
        match rest.split_once('/') {
            None => nodes.push(TreeNode { name: rest.into(), path: join(rest), is_dir: false, children: None }),
            Some((name, rest)) => {
                let path = join(name);
                let at = nodes.iter().position(|n| n.is_dir && n.name == name).unwrap_or_else(|| {
                    nodes.push(TreeNode { name: name.into(), path: path.clone(), is_dir: true, children: Some(vec![]) });
                    nodes.len() - 1
                });
                insert(nodes[at].children.get_or_insert_default(), &path, rest);
            }
        }
    }
    let mut root = vec![];
    for path in files_at(&open(dir)?, Some(parse(oid)?))?.keys() {
        if !ignored(path) && (is_md(path) || is_attachment_path(path)) {
            insert(&mut root, "", path);
        }
    }
    crate::vault::sort_tree(&mut root);
    Ok(root)
}

/// Nombres (sin carpeta ni .md) de las notas que cambiaron en una versión.
pub fn changed_files(dir: &Path, oid: &str) -> Result<Vec<String>> {
    let repo = open(dir)?;
    let c = repo.find_commit(parse(oid)?)?;
    let before = files_at(&repo, c.parent_id(0).ok())?;
    let changed = files_at(&repo, Some(c.id()))?.into_iter().filter(|(p, (blob, _))| {
        !ignored(p) && is_md(p) && before.get(p).map(|b| b.0) != Some(*blob)
    });
    Ok(changed.map(|(p, _)| p.rsplit('/').next().unwrap_or(&p)[..].to_string()).map(|n| n[..n.len() - 3].to_string()).collect())
}

/// Trae los archivos de una versión SIN mover HEAD: el historial sigue de largo.
pub fn restore_tree(dir: &Path, oid: &str) -> Result<()> {
    with_lock(dir, "geode:restore", || {
        let repo = open(dir)?;
        let mut target = files_at(&repo, Some(parse(oid)?))?;
        target.retain(|p, _| !ignored(p));
        write_files(&repo, dir, &target, work_files(&repo, dir)?.keys())
    })
}

/// Versiones (de todas las ramas) donde cambió el contenido de una nota, de vieja a nueva.
pub fn note_history(dir: &Path, path: &str) -> Result<Vec<Value>> {
    let repo = open(dir)?;
    let tips = branches(&repo)?.iter().filter_map(|b| branch_tip(&repo, b)).collect();
    versions_from(&repo, tips, path)
}

/// Versiones de la nota en la línea actual (sin otras ramas), con su texto: para volver atrás.
pub fn note_versions(dir: &Path, path: &str) -> Result<Vec<Value>> {
    let repo = open(dir)?;
    let mut out = versions_from(&repo, head_oid(&repo).into_iter().collect(), path)?;
    for v in &mut out {
        let text = text_at(&repo, parse(v["oid"].as_str().unwrap_or_default())?, path);
        v["text"] = text.strip_prefix('\u{feff}').unwrap_or(&text).into();
    }
    Ok(out)
}

fn versions_from(repo: &Repository, tips: Vec<Oid>, path: &str) -> Result<Vec<Value>> {
    let mut walk = repo.revwalk()?;
    // Ancestros primero: con commits del mismo segundo, la fecha no alcanza para ordenar.
    walk.set_sorting(Sort::TOPOLOGICAL | Sort::TIME | Sort::REVERSE)?;
    for tip in tips {
        walk.push(tip)?;
    }
    let mut blobs: HashMap<Oid, Option<Oid>> = HashMap::new();
    let mut out = vec![];
    for oid in walk {
        let c = repo.find_commit(oid?)?;
        let here = blob_at(repo, c.id(), path);
        blobs.insert(c.id(), here);
        // Un merge que no cambia la nota no cuenta como versión.
        if here.is_some() && c.parent_ids().all(|p| blobs.get(&p).copied().flatten() != here) {
            out.push(node(&c));
        }
    }
    Ok(out)
}

// ── Diffs ───────────────────────────────────────────────────────────────────

fn text_patch(path: &str, old: &str, new: &str, context: u32) -> Result<String> {
    let mut opts = DiffOptions::new();
    opts.context_lines(context).force_text(true);
    let mut patch = Patch::from_buffers(old.as_bytes(), None, new.as_bytes(), None, Some(&mut opts))?;
    let raw = patch.to_buf()?;
    let raw = String::from_utf8_lossy(&raw);
    let body = raw.find("@@ ").map_or("", |i| &raw[i..]);
    Ok(format!("--- {path}\n+++ {path}\n{body}"))
}
fn is_binary(text: &str) -> bool {
    text.contains('\0')
}
fn work_text(dir: &Path, path: &str) -> String {
    fs::read(dir.join(path)).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
}

/// Diff de lo pendiente en las notas, acotado: es lo que lee la IA para titular la versión.
pub fn pending_diff(dir: &Path) -> Result<String> {
    const MAX: usize = 8000;
    let repo = open(dir)?;
    let head = head_oid(&repo);
    let mut out = String::new();
    for Change { path, deleted } in pending(&repo, dir)?.into_iter().filter(|c| is_md(&c.path)) {
        if out.len() > MAX {
            out += "\n… (diff truncado)\n";
            break;
        }
        let old = head.map(|h| text_at(&repo, h, &path)).unwrap_or_default();
        let new = if deleted { String::new() } else { work_text(dir, &path) };
        if is_binary(&old) || is_binary(&new) {
            let verb = if deleted { "borrado" } else if old.is_empty() { "agregado" } else { "modificado" };
            out += &format!("Archivo binario {verb}: {path}\n\n");
        } else {
            out += &format!("{}\n", text_patch(&path, &old, &new, 2)?);
        }
    }
    Ok(out.trim().into())
}

/// Recorre lo pendiente como texto: `each(ruta, estado, antes, ahora)`. Saltea binarios y archivos enormes.
fn each_pending_text(dir: &Path, mut each: impl FnMut(&str, &str, &str, &str) -> Result<()>) -> Result<()> {
    /// Más grande que esto no es una nota: se trata como binario, sin leerlo.
    const MAX_TEXT: u64 = 5 * 1024 * 1024;
    let binary = |path: &Path| {
        use std::io::Read;
        let mut start = vec![];
        let read = fs::File::open(path).and_then(|f| f.take(8192).read_to_end(&mut start));
        read.is_err() || start.contains(&0)
    };
    let repo = open(dir)?;
    let head = head_oid(&repo);
    for Change { path, deleted } in pending(&repo, dir)? {
        let abs = dir.join(&path);
        if !deleted && (fs::metadata(&abs).map_or(u64::MAX, |m| m.len()) > MAX_TEXT || binary(&abs)) {
            continue;
        }
        let old = head.map(|h| text_at(&repo, h, &path)).unwrap_or_default();
        let new = if deleted { String::new() } else { work_text(dir, &path) };
        if is_binary(&old) || is_binary(&new) {
            continue;
        }
        let existed = head.is_some_and(|h| blob_at(&repo, h, &path).is_some());
        let status = if deleted { "deleted" } else if existed { "modified" } else { "added" };
        each(&path, status, &old, &new)?;
    }
    Ok(())
}

/// Líneas agregadas y quitadas sin versionar, en todo el cuaderno.
pub fn pending_line_stat(dir: &Path) -> Result<Value> {
    let (mut added, mut removed) = (0, 0);
    each_pending_text(dir, |_, _, old, new| {
        let mut opts = DiffOptions::new();
        opts.force_text(true);
        let (_, a, r) = Patch::from_buffers(old.as_bytes(), None, new.as_bytes(), None, Some(&mut opts))?.line_stats()?;
        added += a;
        removed += r;
        Ok(())
    })?;
    Ok(json!({"added": added, "removed": removed}))
}

/// Lo mismo que cuenta `pending_line_stat`, archivo por archivo: para mostrarlo.
pub fn pending_files(dir: &Path) -> Result<Vec<Value>> {
    let mut out = vec![];
    each_pending_text(dir, |path, status, old, new| {
        out.push(json!({"path": path, "status": status, "patch": text_patch(path, old, new, 4)?}));
        Ok(())
    })?;
    Ok(out)
}

/// En qué difiere una versión de la actual.
pub fn commit_diff(dir: &Path, oid: &str) -> Result<Vec<Value>> {
    let repo = open(dir)?;
    let oid = parse(oid)?;
    let Some(head) = head_oid(&repo).filter(|h| *h != oid) else { return Ok(vec![]) };
    let (target, current) = (files_at(&repo, Some(oid))?, files_at(&repo, Some(head))?);
    let mut paths: Vec<_> = target.keys().chain(current.keys()).collect::<HashSet<_>>().into_iter().collect();
    paths.sort_by(|a, b| collate(a, b));
    let mut out = vec![];
    for path in paths {
        let status = match (target.get(path), current.get(path)) {
            (Some(a), Some(b)) if a.0 == b.0 => continue,
            (_, None) => "added",
            (None, _) => "deleted",
            _ => "modified",
        };
        let (old, new) = (text_at(&repo, head, path), text_at(&repo, oid, path));
        let patch = if is_binary(&old) || is_binary(&new) {
            format!("Archivo binario ({status})")
        } else {
            text_patch(path, &old, &new, 4)?
        };
        out.push(json!({"path": path, "status": status, "patch": patch}));
    }
    Ok(out)
}
