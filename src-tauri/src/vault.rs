//! Archivos de un cuaderno (una carpeta = un repo). El Markdown en disco es la fuente de verdad.

use crate::attachments::{ATTACHMENTS_DIR, MAX_ATTACHMENT_BYTES, ext_of, is_attachment_path, is_image_path, resolve_relative_src};
use crate::fsx::{atomic_write, normalize, relative, same_path, sanitize_vault_name, welcome_note, with_lock};
use crate::git;
use crate::i18n::{t, tf};
use crate::links::{Files, base_name, dir_name, display_name, is_note_path, line_of, parse_wikilinks, rewrite_links};
use crate::obsidian::{Prop, extract_tags, extract_tasks, read_properties, tag_matches};
use crate::search::{self, Filter, Match, collate, fold, fold_query, head, search_text, tail, utf16};
use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TreeNode {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub children: Option<Vec<TreeNode>>,
}
impl TreeNode {
    fn new(path: &str, is_dir: bool) -> Self {
        Self { name: base_name(path).into(), path: path.into(), is_dir, children: is_dir.then(Vec::new) }
    }
}

/// Carpetas primero, después archivos; alfabético.
pub fn sort_tree(nodes: &mut [TreeNode]) {
    nodes.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| collate(&a.name, &b.name)));
    nodes.iter_mut().filter_map(|n| n.children.as_mut()).for_each(|c| sort_tree(c));
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub path: String,
    pub name_match: bool,
    pub matches: Vec<Match>,
}
#[derive(Serialize, Debug, PartialEq)]
pub struct Backlink {
    pub path: String,
    pub line: usize,
    pub context: String,
}

fn exists_error(path: &str) -> anyhow::Error {
    anyhow!(tf("Ya existe: {path}", &[("path", path)]))
}
fn remove(path: &Path) -> std::io::Result<()> {
    let gone = |e: std::io::Error| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) };
    if path.is_dir() { fs::remove_dir_all(path).or_else(gone) } else { fs::remove_file(path).or_else(gone) }
}
fn copy_all(from: &Path, to: &Path) -> Result<()> {
    if from.is_dir() {
        fs::create_dir_all(to)?;
        for e in fs::read_dir(from)? {
            let e = e?;
            copy_all(&e.path(), &to.join(e.file_name()))?;
        }
    } else {
        fs::copy(from, to)?;
    }
    Ok(())
}
/// Primer nombre libre entre los que propone `name(n)`.
fn free(name: impl Fn(u32) -> String, taken: impl Fn(&str) -> bool) -> String {
    (0..).map(name).find(|n| !taken(n)).unwrap()
}
fn join_rel(dir: &str, name: &str) -> String {
    if dir.is_empty() { name.into() } else { format!("{dir}/{name}") }
}

#[derive(Clone)]
pub struct Vault {
    pub root: PathBuf,
}

impl Vault {
    pub fn open(root: &Path) -> Result<Self> {
        let root = normalize(root);
        if !root.is_dir() {
            bail!(tf("No es una carpeta: {path}", &[("path", &root.display().to_string())]));
        }
        Ok(Self { root })
    }
    pub fn name(&self) -> String {
        self.root.file_name().map_or_else(|| self.root.display().to_string(), |n| n.to_string_lossy().into_owned())
    }
    pub fn info(&self) -> Value {
        json!({"root": self.root.display().to_string(), "name": self.name()})
    }

    /// Ruta absoluta de algo DENTRO del cuaderno. Toda ruta que llega de afuera pasa por acá.
    pub fn abs(&self, rel: &str) -> Result<PathBuf> {
        crate::fsx::inside(&self.root, rel)
            .filter(|p| *p != self.root)
            .ok_or_else(|| anyhow!(tf("Ruta fuera del cuaderno: {path}", &[("path", rel)])))
    }
    pub fn exists(&self, rel: &str) -> bool {
        self.abs(rel).is_ok_and(|p| p.exists())
    }

    pub fn tree(&self) -> Result<Vec<TreeNode>> {
        fn read(abs: &Path, rel: &str) -> Result<Vec<TreeNode>> {
            let mut nodes = vec![];
            for e in fs::read_dir(abs)? {
                let e = e?;
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') || name == "node_modules" {
                    continue;
                }
                let path = join_rel(rel, &name);
                let kind = e.file_type()?;
                if kind.is_dir() {
                    nodes.push(TreeNode { children: Some(read(&e.path(), &path)?), ..TreeNode::new(&path, true) });
                } else if kind.is_file() && (is_note_path(&name) || is_attachment_path(&name)) {
                    nodes.push(TreeNode::new(&path, false));
                }
            }
            Ok(nodes)
        }
        let mut nodes = read(&self.root, "")?;
        sort_tree(&mut nodes);
        Ok(nodes)
    }

    /// Rutas de todo lo que muestra el árbol.
    pub fn list_files(&self) -> Result<Vec<String>> {
        fn walk(nodes: Vec<TreeNode>, out: &mut Vec<String>) {
            for n in nodes {
                match n.children {
                    Some(c) => walk(c, out),
                    None => out.push(n.path),
                }
            }
        }
        let mut out = vec![];
        walk(self.tree()?, &mut out);
        Ok(out)
    }

    pub fn read_note(&self, rel: &str) -> Result<String> {
        let bytes = fs::read(self.abs(rel)?).with_context(|| rel.to_string())?;
        Ok(String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()))
    }
    pub fn write_note(&self, rel: &str, content: &str) -> Result<()> {
        atomic_write(&self.abs(rel)?, content)
    }

    /// Nota nueva con nombre libre en `dir` ("" = raíz).
    pub fn create_note(&self, dir: &str) -> Result<TreeNode> {
        let name = |n| join_rel(dir, &if n == 0 { "Nueva nota.md".into() } else { format!("Nueva nota {n}.md") });
        let rel = free(name, |p| self.exists(p));
        self.write_note(&rel, "# Nueva nota\n\n")?;
        Ok(TreeNode::new(&rel, false))
    }
    pub fn create_folder(&self, dir: &str) -> Result<TreeNode> {
        let name = |n| join_rel(dir, &if n == 0 { "Nueva carpeta".into() } else { format!("Nueva carpeta {n}") });
        let rel = free(name, |p| self.exists(p));
        fs::create_dir_all(self.abs(&rel)?)?;
        Ok(TreeNode::new(&rel, true))
    }
    /// Nota en una ruta exacta. Nunca pisa.
    pub fn create_note_at(&self, path: &str, content: &str) -> Result<TreeNode> {
        let clean = path.replace('\\', "/");
        let clean = clean.trim_start_matches('/');
        let rel = if is_note_path(clean) { clean.to_string() } else { format!("{clean}.md") };
        if self.abs(&rel)?.exists() {
            return Err(exists_error(&rel));
        }
        self.write_note(&rel, content)?;
        Ok(TreeNode::new(&rel, false))
    }

    pub fn rename(&self, from: &str, to: &str) -> Result<()> {
        let (a, b) = (self.abs(from)?, self.abs(to)?);
        // Cambiar solo mayúsculas apunta al MISMO archivo: no es una colisión.
        if !same_path(&a, &b) && b.exists() {
            return Err(exists_error(to));
        }
        Ok(if a != b { fs::rename(a, b)? })
    }
    pub fn delete(&self, rel: &str) -> Result<()> {
        Ok(remove(&self.abs(rel)?)?)
    }

    /// "X copia", "X copia 2"…
    pub fn duplicate(&self, rel: &str) -> Result<TreeNode> {
        let src = self.abs(rel)?;
        let is_dir = src.is_dir();
        let name = base_name(rel);
        let dot = if is_dir { None } else { name.rfind('.').filter(|i| *i > 0) };
        let (stem, ext) = name.split_at(dot.unwrap_or(name.len()));
        let copy = |n| join_rel(dir_name(rel), &if n == 0 { format!("{stem} copia{ext}") } else { format!("{stem} copia {}{ext}", n + 1) });
        let dest = free(copy, |p| self.exists(p));
        if is_dir { copy_all(&src, &self.abs(&dest)?)? } else { atomic_write(&self.abs(&dest)?, fs::read(&src)?)? }
        Ok(TreeNode::new(&dest, is_dir))
    }

    /// Todas las notas con su texto. Las ilegibles se saltean.
    fn notes(&self, paths: &[String]) -> Vec<(String, String)> {
        paths.iter().filter(|p| is_note_path(p)).filter_map(|p| Some((p.clone(), self.read_note(p).ok()?))).collect()
    }

    pub fn search(&self, query: &str) -> Result<Vec<SearchResult>> {
        const MAX_FILES: usize = 200;
        let q = query.trim();
        if let Some(tag) = q.strip_prefix('#')
            && !tag.is_empty()
            && !tag.contains(|c: char| c == '#' || c.is_whitespace())
        {
            return self.search_tag(tag, MAX_FILES);
        }
        let (text, filters) = search::parse_query(query);
        let q = fold_query(&text);
        if q.is_empty() && filters.is_empty() {
            return Ok(vec![]);
        }
        let mut out = vec![];
        for (path, text) in self.notes(&self.list_files()?) {
            if !search::matches_filters(&text, &filters) {
                continue;
            }
            if q.is_empty() {
                // Solo filtros: se muestran los renglones de las propiedades.
                out.push(SearchResult { path, name_match: false, matches: property_matches(&text, &filters) });
                continue;
            }
            let name_match = fold_query(display_name(&path)).contains(&q);
            let matches = search_text(&text, &q, 20);
            if name_match || !matches.is_empty() {
                out.push(SearchResult { path, name_match, matches });
            }
        }
        let key = |r: &SearchResult| std::cmp::Reverse((r.name_match, r.matches.len()));
        out.sort_by(|a, b| key(a).cmp(&key(b)).then_with(|| collate(&a.path, &b.path)));
        out.truncate(MAX_FILES);
        Ok(out)
    }

    fn search_tag(&self, tag: &str, max: usize) -> Result<Vec<SearchResult>> {
        let mut out = vec![];
        for (path, text) in self.notes(&self.list_files()?) {
            let lines: Vec<&str> = text.split('\n').collect();
            let mut seen = HashSet::new();
            let mut matches = vec![];
            for hit in extract_tags(&text).into_iter().filter(|h| tag_matches(&h.tag, tag)) {
                let declared = || lines.iter().position(|l| l.starts_with("tag") && l.contains(':')).unwrap_or(0);
                let ln = hit.line.unwrap_or_else(declared);
                if !seen.insert(ln) {
                    continue;
                }
                let line = lines[ln];
                let found = regex::RegexBuilder::new(&format!("#?{}", regex::escape(&hit.tag))).case_insensitive(true).build()?.find(line);
                let r = found.map_or(0..0, |m| m.range());
                matches.push(Match {
                    line: ln,
                    col: utf16(&line[..r.start]),
                    length: utf16(&line[r.clone()]),
                    before: tail(&line[..r.start], 40).trim_start().into(),
                    text: line[r.clone()].into(),
                    after: head(&line[r.end..], 80).into(),
                });
            }
            if !matches.is_empty() {
                out.push(SearchResult { path, name_match: false, matches });
            }
        }
        out.sort_by(|a, b| b.matches.len().cmp(&a.matches.len()).then_with(|| collate(&a.path, &b.path)));
        out.truncate(max);
        Ok(out)
    }

    /// Tareas sin marcar de todas las notas. Las plantillas no cuentan: sus casillas son el molde.
    pub fn tasks(&self) -> Result<Vec<Value>> {
        let mut paths = self.list_files()?;
        paths.retain(|p| !p.to_lowercase().starts_with("plantillas/"));
        let mut out = vec![];
        for (path, text) in self.notes(&paths) {
            for task in extract_tasks(&text).into_iter().filter(|x| !x.done) {
                out.push(json!({"path": path, "line": task.line, "done": false, "text": task.text}));
            }
        }
        Ok(out)
    }

    /// Etiquetas con cuántas notas las usan, de más a menos.
    pub fn tags(&self) -> Result<Vec<(String, usize)>> {
        let mut counts: HashMap<String, (String, usize)> = HashMap::new();
        for (_, text) in self.notes(&self.list_files()?) {
            let mut seen = HashSet::new();
            for tag in extract_tags(&text).into_iter().map(|h| h.tag).filter(|t| seen.insert(t.to_lowercase())) {
                counts.entry(tag.to_lowercase()).or_insert((tag, 0)).1 += 1;
            }
        }
        let mut out: Vec<_> = counts.into_values().collect();
        out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| collate(&a.0, &b.0)));
        Ok(out)
    }

    /// Favoritas: van con la carpeta pero fuera del historial.
    pub fn bookmarks(&self) -> Vec<String> {
        let raw = fs::read(self.root.join(".geode").join("marcadores.json")).ok();
        let list = raw.and_then(|r| serde_json::from_slice::<Vec<Value>>(&r).ok()).unwrap_or_default();
        list.iter().filter_map(|v| v.as_str().map(String::from)).collect()
    }
    pub fn set_bookmarks(&self, paths: Vec<String>) -> Result<()> {
        for p in &paths {
            self.abs(p)?;
        }
        let mut seen = HashSet::new();
        let unique: Vec<_> = paths.into_iter().filter(|p| seen.insert(p.clone())).take(500).collect();
        atomic_write(&self.root.join(".geode").join("marcadores.json"), serde_json::to_string_pretty(&unique)?)
    }

    /// Vistas en tabla guardadas: como las favoritas, van con la carpeta y fuera del
    /// historial. Su forma la conoce la interfaz.
    pub fn views(&self) -> Value {
        let raw = fs::read(self.root.join(".geode").join("vistas.json")).ok();
        raw.and_then(|r| serde_json::from_slice(&r).ok()).filter(Value::is_array).unwrap_or_else(|| json!([]))
    }
    pub fn set_views(&self, views: &Value) -> Result<()> {
        ensure!(views.as_array().is_some_and(|v| v.len() <= 200), "vistas inválidas");
        atomic_write(&self.root.join(".geode").join("vistas.json"), serde_json::to_string_pretty(views)?)
    }

    /// Notas de `folder` ("" = todas) que cumplen `query`, con sus propiedades y tareas.
    pub fn table(&self, folder: &str, query: &str) -> Result<Vec<Value>> {
        let (words, filters) = search::parse_query(query);
        let words = fold_query(&words);
        let under = format!("{folder}/");
        let mut paths = self.list_files()?;
        paths.retain(|p| folder.is_empty() || p.starts_with(&under));
        let mut out = vec![];
        for (path, text) in self.notes(&paths) {
            let found = words.is_empty() || fold(display_name(&path)).contains(&words) || fold(&text).contains(&words);
            if !found || !search::matches_filters(&text, &filters) {
                continue;
            }
            let props: serde_json::Map<String, Value> = read_properties(&text)
                .into_iter()
                .map(|(k, v)| {
                    let v = match v {
                        Prop::Null => Value::Null,
                        Prop::Bool(b) => b.into(),
                        Prop::Text(t) => t.into(),
                        Prop::List(l) => l.into(),
                    };
                    (k, v)
                })
                .collect();
            let tasks = extract_tasks(&text);
            let done = tasks.iter().filter(|x| x.done).count();
            out.push(json!({"path": path, "props": props, "tasks": {"done": done, "total": tasks.len()}}));
        }
        Ok(out)
    }

    /// Todas las notas y qué par está enlazado (una vez cada par).
    pub fn graph(&self) -> Result<Value> {
        let paths = self.list_files()?;
        let files = Files::new(&paths);
        let notes = self.notes(&paths);
        let at: HashMap<&str, usize> = notes.iter().enumerate().map(|(i, n)| (n.0.as_str(), i)).collect();
        let mut links = std::collections::BTreeSet::new();
        for (i, (path, text)) in notes.iter().enumerate() {
            for link in parse_wikilinks(text) {
                let to = files.resolve(&link.target, Some(path)).and_then(|p| at.get(p));
                if let Some(&j) = to.filter(|j| **j != i) {
                    links.insert((i.min(j), i.max(j)));
                }
            }
        }
        Ok(json!({"nodes": notes.iter().map(|n| &n.0).collect::<Vec<_>>(), "links": links}))
    }

    pub fn is_obsidian(&self) -> bool {
        self.root.join(".obsidian").is_dir()
    }
    /// Ajustes de Obsidian que se respetan: dónde van los adjuntos y el estilo de enlace.
    pub fn obsidian_config(&self) -> Value {
        if !self.is_obsidian() {
            return json!({"isObsidian": false, "attachmentFolder": null, "useWikilinks": false});
        }
        let raw = fs::read(self.root.join(".obsidian").join("app.json")).unwrap_or_default();
        let app: Value = serde_json::from_slice(&raw).unwrap_or_default();
        json!({
            "isObsidian": true,
            "attachmentFolder": app["attachmentFolderPath"].as_str(),
            "useWikilinks": app["useMarkdownLinks"] != true,
        })
    }
    fn attachment_dir(&self, note: Option<&str>) -> String {
        let config = self.obsidian_config();
        let Some(folder) = config["attachmentFolder"].as_str() else { return ATTACHMENTS_DIR.into() };
        let here = note.map(dir_name).unwrap_or_default();
        match folder.trim() {
            "" | "/" => String::new(),
            "." | "./" => here.into(),
            f => match f.strip_prefix("./") {
                Some(sub) => join_rel(here, sub),
                None => f.trim_matches('/').into(),
            },
        }
    }

    /// Notas que enlazan a `target`, con el renglón de cada enlace.
    pub fn backlinks(&self, target: &str) -> Result<Vec<Backlink>> {
        let paths = self.list_files()?;
        let files = Files::new(&paths);
        let mut out = vec![];
        for (path, text) in self.notes(&paths).into_iter().filter(|n| n.0 != target) {
            let mut seen = HashSet::new();
            for link in parse_wikilinks(&text) {
                let line = line_of(&text, link.range.start);
                if files.resolve(&link.target, Some(&path)) == Some(target) && seen.insert(line) {
                    let raw = text.split('\n').nth(line).unwrap_or_default();
                    out.push(Backlink { path: path.clone(), line, context: head(raw.trim(), 200).into() });
                }
            }
        }
        out.sort_by(|a, b| collate(&a.path, &b.path).then(a.line.cmp(&b.line)));
        Ok(out)
    }

    /// Qué notas hay que reescribir porque `from` pasó a ser `to` (ya movido en disco).
    pub fn plan_link_updates(&self, from: &str, to: &str) -> Result<BTreeMap<String, String>> {
        let new_paths = self.list_files()?;
        let back: HashMap<String, String> = if self.abs(to)?.is_dir() {
            let under = format!("{to}/");
            new_paths.iter().filter(|p| p.starts_with(&under)).map(|p| (p.clone(), format!("{from}{}", &p[to.len()..]))).collect()
        } else {
            HashMap::from([(to.into(), from.into())])
        };
        let renames = back.iter().map(|(n, o)| (o.clone(), n.clone())).collect();
        let old_paths: Vec<String> = new_paths.iter().map(|p| back.get(p).unwrap_or(p).clone()).collect();
        let (old, new) = (Files::new(&old_paths), Files::new(&new_paths));
        let changed = self.notes(&new_paths).into_iter().filter_map(|(path, text)| {
            // Los enlaces relativos se resuelven desde donde estaba la nota ANTES.
            let updated = rewrite_links(&text, back.get(&path).unwrap_or(&path), &renames, &old, &new)?;
            Some((path, updated))
        });
        Ok(changed.collect())
    }
    pub fn apply_link_updates(&self, plan: &BTreeMap<String, String>) -> Result<()> {
        plan.iter().try_for_each(|(path, text)| self.write_note(path, text))
    }

    /// Guarda una imagen pegada. Nunca pisa otra.
    pub fn save_attachment(&self, name: &str, data: &[u8], note: Option<&str>) -> Result<String> {
        if !is_image_path(name) {
            bail!(t("Solo se pueden adjuntar imágenes"));
        }
        if data.len() > MAX_ATTACHMENT_BYTES {
            bail!(t("La imagen es demasiado grande (máximo 25 MB)"));
        }
        let ext = ext_of(name);
        let base = base_name(name);
        let mut stem = base[..base.len() - ext.len() - 1].to_string();
        stem.retain(|c| !r##"<>:"/\|?*#^[]"##.contains(c) && c >= ' ');
        let mut stem = stem.trim().to_string();
        if ["", "image", "imagen", "clipboard", "pasted", "screenshot"].contains(&stem.to_lowercase().as_str()) {
            stem = tf("Pegado {date}", &[("date", &chrono::Local::now().format("%Y-%m-%d %H%M%S").to_string())]);
        }
        let dir = self.attachment_dir(note);
        let candidate = |n| join_rel(&dir, &if n == 0 { format!("{stem}.{ext}") } else { format!("{stem} {}.{ext}", n + 1) });
        let rel = free(candidate, |p| self.exists(p));
        atomic_write(&self.abs(&rel)?, data)?;
        Ok(rel)
    }
}

fn property_matches(text: &str, filters: &[Filter]) -> Vec<Match> {
    let mut seen = HashSet::new();
    let keys = filters.iter().filter_map(|f| match f {
        Filter::Prop { key, negate: false, .. } => Some(key),
        _ => None,
    });
    keys.filter_map(|k| search::property_line(text, k))
        .filter(|ln| seen.insert(*ln))
        .map(|ln| {
            let line = text.split('\n').nth(ln).unwrap_or_default().trim_end_matches('\r');
            let (key, rest) = line.split_at(line.find(':').map_or(0, |i| i + 1));
            Match { line: ln, col: 0, length: utf16(key), before: String::new(), text: key.into(), after: head(rest, 80).into() }
        })
        .collect()
}

/// Crea la carpeta de un cuaderno nuevo con su `Bienvenida.md`. Si el nombre está tomado,
/// numera: la carpeta se crea de forma exclusiva, así nunca se siembra sobre una ajena.
pub fn create_local(name: &str, base: &Path) -> Result<PathBuf> {
    let safe = sanitize_vault_name(name);
    if !base.is_dir() {
        fs::create_dir_all(base)?;
    }
    let mut n = 1;
    let dir = loop {
        let dir = base.join(if n == 1 { safe.clone() } else { format!("{safe} ({n})") });
        match fs::create_dir(&dir) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => n += 1,
            r => {
                r?;
                break dir;
            }
        }
    };
    if let Err(e) = atomic_write(&dir.join("Bienvenida.md"), welcome_note()) {
        let _ = fs::remove_dir_all(&dir);
        return Err(e);
    }
    Ok(dir)
}

// ── Mover entre cuadernos ───────────────────────────────────────────────────

/// Adjuntos del cuaderno que usa una nota (enlaces wiki y Markdown).
fn attachments_of(text: &str, note: &str, paths: &[String], files: &Files) -> Vec<String> {
    static MD_LINK: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"\]\(\s*(?:<([^>\n]+)>|((?:[^()\s]|\([^()\s]*\))+))").unwrap());
    let wiki = parse_wikilinks(text).into_iter().filter_map(|l| files.resolve(&l.target, Some(note)).map(String::from));
    let md = MD_LINK.captures_iter(text).filter_map(|c| resolve_relative_src(note, c.get(1).or(c.get(2))?.as_str()));
    wiki.chain(md).filter(|p| is_attachment_path(p) && paths.contains(p)).collect()
}

/// Mueve una nota o carpeta a otro cuaderno, con su historial y sus adjuntos. Nunca pisa.
///
/// El orden es lo que garantiza que nada se pierda: versionar el origen → copiar → versionar
/// el destino → recién ahí borrar del origen. Un corte deja, a lo sumo, la nota en los dos.
pub fn move_to_vault(from_root: &Path, to_root: &Path, path: &str) -> Result<()> {
    let (from, to) = (Vault::open(from_root)?, Vault::open(to_root)?);
    let src = from.abs(path)?;
    let rel = relative(&from.root, &src);
    if rel.split('/').any(|p| p.starts_with('.')) {
        bail!(tf("No se puede mover: {path}", &[("path", &rel)]));
    }
    if same_path(&from.root, &to.root) {
        bail!(t("Ya está en ese cuaderno"));
    }
    let lower = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
    if lower(&to.root).starts_with(lower(&src)) {
        bail!(t("El cuaderno de destino está dentro de esa carpeta"));
    }
    let inside = |p: &str| p == rel || p.starts_with(&format!("{rel}/"));
    let name = base_name(&rel);
    let taken = |p: &str| anyhow!(tf("Ya existe en el otro cuaderno: {path}", &[("path", p)]));

    with_lock(&from.root, "geode:move", || {
        with_lock(&to.root, "geode:move", || {
            git::ensure_repo(&to.root)?;
            let before = tf("Antes de mover \"{name}\"", &[("name", name)]);
            git::commit(&from.root, &before)?;

            let paths = from.list_files()?;
            let files = Files::new(&paths);
            let (mut used, mut others) = (HashSet::new(), vec![]);
            for (note, text) in from.notes(&paths) {
                if inside(&note) {
                    used.extend(attachments_of(&text, &note, &paths, &files).into_iter().filter(|a| !inside(a)));
                } else {
                    others.push(text);
                }
            }
            // Los choques se resuelven TODOS antes de copiar.
            if !src.exists() {
                bail!(tf("No existe la nota \"{path}\"", &[("path", &rel)]));
            }
            if to.exists(&rel) {
                return Err(taken(&rel));
            }
            let mut to_copy = vec![rel.clone()];
            for a in &used {
                if !to.exists(a) {
                    to_copy.push(a.clone());
                } else if fs::read(from.abs(a)?)? != fs::read(to.abs(a)?)? {
                    return Err(taken(a));
                }
            }

            let mut copied = vec![];
            let mut copy = || -> Result<()> {
                for p in &to_copy {
                    let dest = to.abs(p)?;
                    fs::create_dir_all(dest.parent().context("ruta")?)?;
                    copied.push(dest.clone());
                    copy_all(&from.abs(p)?, &dest)?;
                }
                let message = tf("Movió \"{name}\" desde \"{vault}\"", &[("name", name), ("vault", &from.name())]);
                git::import_paths(&to.root, &from.root, &to_copy, &message)?;
                Ok(())
            };
            if let Err(e) = copy() {
                // El origen sigue intacto: se deshace la copia a medias.
                copied.iter().for_each(|d| drop(remove(d)));
                return Err(e);
            }

            // Si otro programa editó el origen mientras tanto, queda versionado.
            git::commit(&from.root, &before)?;
            let encoded = |a: &str| percent_encoding::utf8_percent_encode(base_name(a), percent_encoding::NON_ALPHANUMERIC).to_string();
            // Un adjunto se va solo si ninguna nota que se queda lo nombra.
            let mentioned = |a: &str| {
                others.iter().any(|x| {
                    x.contains(base_name(a)) || percent_encoding::percent_decode_str(x).decode_utf8_lossy().contains(base_name(a)) || x.contains(&encoded(a))
                })
            };
            for p in std::iter::once(&rel).chain(used.iter().filter(|a| !mentioned(a))) {
                remove(&from.abs(p)?).map_err(|_| {
                    anyhow!(t("Se copió al otro cuaderno, pero no se pudo quitar de este. Cerrá los programas que lo usen y eliminalo a mano."))
                })?;
            }
            git::commit(&from.root, &tf("Movió \"{name}\" a \"{vault}\"", &[("name", name), ("vault", &to.name())]))?;
            Ok(())
        })
    })
}
