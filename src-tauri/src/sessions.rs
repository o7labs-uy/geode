//! Conversaciones con el agente, guardadas en el cuaderno: `.geode/sesiones/<id>.json`.
//! Son la memoria de la persona (las vuelve a abrir) y la del agente (las busca y las lee).
//!
//! No van en el árbol de versiones de las notas: volver atrás en el tiempo no puede borrar
//! una charla, y un Geode anterior rechaza cualquier versión que traiga algo en `.geode`. Si
//! la persona lo activa, se respaldan en una rama aparte del mismo repositorio.

use crate::fsx::{atomic_write, now_ms, with_lock, with_lock_or_proceed};
use crate::git::{self, Author};
use crate::i18n::t;
use crate::search::{fold, fold_query, search_text};
use anyhow::{Context, Result, anyhow, bail};
use git2::Oid;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind::NotFound;
use std::path::{Path, PathBuf};

const DIR: &str = ".geode/sesiones";
/// Borrar mueve acá: nada se pierde.
const TRASH: &str = ".geode/sesiones-borradas";
const SETTINGS: &str = ".geode/sesiones-ajustes.json";
/// Rama del respaldo en la nube. No es una rama local: no aparece en el árbol de versiones.
const BRANCH: &str = "geode-sesiones";
/// Lo último que quedó igual acá y en la nube.
const SYNCED: &str = "refs/geode/sesiones";
const UPLOADING: &str = "refs/geode/sesiones-subiendo";

/// Un pedido y lo que pasó con él. `answer` queda en `None` si falló o se detuvo.
#[derive(Serialize, Deserialize, Clone)]
pub struct Exchange {
    pub question: String,
    #[serde(default)]
    pub steps: Vec<Value>,
    pub answer: Option<String>,
    #[serde(default)]
    pub failed: bool,
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Session {
    pub title: String,
    pub created: i64,
    pub updated: i64,
    pub exchanges: Vec<Exchange>,
}

/// El id es el nombre del archivo: letras, números y guiones, empezando por la fecha.
fn valid(id: &str) -> bool {
    id.len() <= 80 && id.starts_with(|c: char| c.is_ascii_digit()) && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}
fn file(root: &Path, dir: &str, id: &str) -> Result<PathBuf> {
    if !valid(id) {
        bail!(t("Esa conversación no existe"));
    }
    Ok(root.join(dir).join(format!("{id}.json")))
}

pub fn read(root: &Path, id: &str) -> Result<Session> {
    let raw = fs::read(file(root, DIR, id)?).map_err(|_| anyhow!(t("Esa conversación no existe")))?;
    serde_json::from_slice(&raw).map_err(|_| anyhow!(t("No se pudo leer esa conversación")))
}
fn write(root: &Path, id: &str, session: &Session) -> Result<()> {
    // Quien use git por su cuenta en esta carpeta tampoco sube lo interno de Geode.
    let ignore = root.join(".geode/.gitignore");
    if !ignore.exists() {
        atomic_write(&ignore, "*\n")?;
    }
    atomic_write(&file(root, DIR, id)?, serde_json::to_string_pretty(session)?)
}

/// Anota el pedido ANTES de empezar: si la app se cierra en el medio, queda.
pub fn begin(root: &Path, id: &str, question: &str) -> Result<()> {
    with_lock_or_proceed(root, "geode:sessions", || {
        let now = now_ms();
        let mut session = if file(root, DIR, id)?.exists() {
            read(root, id)?
        } else {
            let line = question.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
            Session { title: line.chars().take(80).collect(), created: now, updated: now, exchanges: vec![] }
        };
        session.updated = now;
        session.exchanges.push(Exchange { question: question.into(), steps: vec![], answer: None, failed: false });
        write(root, id, &session)
    })
}
/// Completa el último pedido con lo que pasó.
pub fn finish(root: &Path, id: &str, done: Exchange) -> Result<()> {
    with_lock_or_proceed(root, "geode:sessions", || {
        let mut session = read(root, id)?;
        session.updated = now_ms();
        match session.exchanges.last_mut().filter(|x| x.answer.is_none() && x.question == done.question) {
            Some(last) => *last = done,
            None => session.exchanges.push(done),
        }
        write(root, id, &session)
    })
}

fn relocate(root: &Path, id: &str, from: &str, to: &str) -> Result<()> {
    with_lock(root, "geode:sessions", || {
        let (from, to) = (file(root, from, id)?, file(root, to, id)?);
        fs::create_dir_all(to.parent().context("carpeta")?)?;
        fs::rename(from, to).map_err(|_| anyhow!(t("Esa conversación no existe")))
    })
}
pub fn delete(root: &Path, id: &str) -> Result<()> {
    relocate(root, id, DIR, TRASH)
}
pub fn restore(root: &Path, id: &str) -> Result<()> {
    if file(root, DIR, id)?.exists() {
        bail!(t("Esa conversación ya está en la lista"));
    }
    relocate(root, id, TRASH, DIR)
}

fn ids(root: &Path) -> Vec<String> {
    let names = fs::read_dir(root.join(DIR)).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned());
    names.filter_map(|n| n.strip_suffix(".json").filter(|id| valid(id)).map(String::from)).collect()
}
/// De la más reciente a la más vieja. Un archivo ilegible se saltea.
// ponytail: lee todos los archivos cada vez; con miles de charlas haría falta un índice.
fn all(root: &Path) -> Vec<(String, Session)> {
    let mut out: Vec<_> = ids(root).into_iter().filter_map(|id| Some((id.clone(), read(root, &id).ok()?))).collect();
    out.sort_by_key(|(_, s)| std::cmp::Reverse(s.updated));
    out
}
pub fn list(root: &Path) -> Vec<Value> {
    all(root).into_iter().map(|(id, s)| json!({"id": id, "title": s.title, "updated": s.updated})).collect()
}

// ── Memoria del agente ───────────────────────────────────────────────────────────

pub fn tools() -> [Value; 2] {
    [
        json!({
            "name": "search_sessions",
            "description": "Busca en las conversaciones anteriores con el usuario las que tienen TODAS las palabras. Devuelve id, título, fecha y fragmentos.",
            "inputSchema": {"type": "object", "properties": {"query": {"type": "string"}}, "required": ["query"]},
        }),
        json!({
            "name": "read_session",
            "description": "Lee una conversación anterior por su id.",
            "inputSchema": {"type": "object", "properties": {"id": {"type": "string"}}, "required": ["id"]},
        }),
    ]
}
fn day(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms).map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d").to_string()).unwrap_or_default()
}
fn as_text(s: &Session) -> String {
    let one = |x: &Exchange| format!("USUARIO: {}\n\nAGENTE: {}", x.question, x.answer.as_deref().unwrap_or("(sin respuesta)"));
    s.exchanges.iter().map(one).collect::<Vec<_>>().join("\n\n")
}
/// Las últimas, para que el agente sepa de qué se habló sin tener que buscar.
pub fn recent(root: &Path, current: &str) -> String {
    let others = all(root).into_iter().filter(|(id, _)| id != current).take(10);
    let lines: Vec<_> = others.map(|(id, s)| json!({"id": id, "title": s.title, "date": day(s.updated)}).to_string()).collect();
    if lines.is_empty() { "ninguna".into() } else { lines.join("\n") }
}
/// `None` si la herramienta no es de sesiones.
pub fn run(root: &Path, current: &str, tool: &str, args: &Value) -> Option<Result<String, String>> {
    let arg = |key: &str| args[key].as_str().unwrap_or_default();
    match tool {
        "read_session" => Some(read(root, arg("id")).map(|s| format!("{} ({})\n\n{}", s.title, day(s.updated), as_text(&s))).map_err(|e| e.to_string())),
        "search_sessions" => {
            let query = fold_query(arg("query"));
            let terms: Vec<&str> = query.split_whitespace().collect();
            if terms.is_empty() {
                return Some(Err("Falta query".into()));
            }
            let hit = |(id, s): (String, Session)| {
                let text = as_text(&s);
                let folded = fold(&format!("{}\n{text}", s.title));
                terms.iter().all(|t| folded.contains(t)).then(|| {
                    let found: BTreeSet<String> = terms
                        .iter()
                        .flat_map(|t| search_text(&text, t, 3))
                        .map(|m| format!("{}{}{}", m.before, m.text, m.after).trim().to_string())
                        .collect();
                    json!({"id": id, "title": s.title, "date": day(s.updated), "matches": found})
                })
            };
            let hits: Vec<_> = all(root).into_iter().filter(|(id, _)| id != current).filter_map(hit).take(10).collect();
            Some(Ok(Value::from(hits).to_string()))
        }
        _ => None,
    }
}

// ── Respaldo ─────────────────────────────────────────────────────────────────────

/// ¿Las conversaciones de este cuaderno van a GitHub? Solo si la persona lo activó.
pub fn cloud(root: &Path) -> bool {
    let raw = fs::read(root.join(SETTINGS)).ok();
    raw.and_then(|r| serde_json::from_slice::<Value>(&r).ok()).is_some_and(|v| v["cloud"] == true)
}
pub fn set_cloud(root: &Path, on: bool) -> Result<()> {
    atomic_write(&root.join(SETTINGS), json!({"cloud": on}).to_string())
}

/// Junta las conversaciones de acá con las de la nube y sube el resultado.
pub fn sync(root: &Path, url: &str, token: &str) -> Result<()> {
    let remote = git::fetch_tip(root, url, BRANCH, token)?;
    let Some(tip) = with_lock(root, "geode:sessions", || integrate(root, remote))? else { return Ok(()) };
    let repo = git::open(root)?;
    if remote != Some(tip) {
        repo.reference(UPLOADING, tip, true, "sessions")?;
        git::push_ref(&repo, url, token, &format!("{UPLOADING}:refs/heads/{BRANCH}"))?;
    }
    // Recién cuando subió: es la base con la que se compara la próxima vez.
    repo.reference(SYNCED, tip, true, "sessions")?;
    Ok(())
}

/// Merge de tres puntas por archivo. Si una charla siguió en los dos lados, quedan las dos.
/// Devuelve lo que tiene que quedar en la nube, o `None` si no hay ninguna conversación.
fn integrate(root: &Path, remote: Option<Oid>) -> Result<Option<Oid>> {
    let repo = git::open(root)?;
    let files = |commit: Option<Oid>| -> Result<BTreeMap<String, Oid>> {
        let files = git::files_at(&repo, commit)?.into_iter();
        Ok(files.filter_map(|(p, (blob, _))| Some((p.strip_suffix(".json").filter(|id| valid(id))?.to_string(), blob))).collect())
    };
    // Si la nube no viene de lo último sincronizado (otro repositorio, rama borrada), no hay
    // base: se suman los dos lados y no se borra nada.
    let base = repo.refname_to_id(SYNCED).ok();
    let base = base.filter(|b| remote.is_some_and(|r| r == *b || repo.graph_descendant_of(r, *b).unwrap_or(false)));
    let (old, theirs) = (files(base)?, files(remote)?);
    let mut disk = BTreeMap::new();
    for id in ids(root) {
        match fs::read(file(root, DIR, &id)?) {
            Ok(raw) => drop(disk.insert(id, repo.blob(&raw)?)),
            Err(e) if e.kind() == NotFound => {}
            Err(e) => return Err(e.into()), // ilegible no es borrada
        }
    }
    // Falta la carpeta entera: no es que se borraron todas, una por una.
    let ours = if root.join(DIR).is_dir() { disk.clone() } else { old.clone() };

    let mut merged = BTreeMap::new();
    for id in ours.keys().chain(theirs.keys()).collect::<BTreeSet<_>>() {
        let (b, o, r) = (old.get(id), ours.get(id), theirs.get(id));
        let keep = if o == r || r == b {
            o
        } else if o == b {
            r
        } else {
            if let (Some(_), Some(r)) = (o, r) {
                merged.insert(format!("{id}-{}", &r.to_string()[..6]), *r);
            }
            o.or(r) // borrada de un lado y seguida del otro: gana la que existe
        };
        if let Some(blob) = keep {
            merged.insert(id.clone(), *blob);
        }
    }
    for (id, blob) in merged.iter().filter(|(id, blob)| disk.get(*id) != Some(blob)) {
        atomic_write(&file(root, DIR, id)?, repo.find_blob(*blob)?.content())?;
    }
    for id in disk.keys().filter(|id| !merged.contains_key(*id)) {
        delete(root, id)?;
    }

    if merged.is_empty() && remote.is_none() {
        return Ok(None);
    }
    let mut tree = repo.treebuilder(None)?;
    for (id, blob) in &merged {
        tree.insert(format!("{id}.json"), *blob, 0o100644)?;
    }
    let tree = tree.write()?;
    if let Some(r) = remote.filter(|r| repo.find_commit(*r).is_ok_and(|c| c.tree_id() == tree)) {
        return Ok(Some(r));
    }
    let me = Author::local().signature()?;
    let parents: Vec<_> = remote.into_iter().collect();
    Ok(Some(git::write_commit(&repo, tree, &parents, "Conversaciones con el agente\n", &me, &me)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "2026-12-30-10-00-00-abc";
    fn ask(root: &Path, id: &str, question: &str, answer: &str) {
        begin(root, id, question).unwrap();
        finish(root, id, Exchange { question: question.into(), steps: vec![], answer: Some(answer.into()), failed: false }).unwrap();
    }
    fn vault(dir: &Path, name: &str) -> PathBuf {
        let root = crate::fsx::normalize(&dir.join(name));
        fs::create_dir(&root).unwrap();
        git::ensure_repo(&root).unwrap();
        root
    }

    #[test]
    fn a_conversation_is_kept_and_found_again() {
        let dir = tempfile::tempdir().unwrap();
        let root = vault(dir.path(), "v");
        ask(&root, ID, "\n¿Qué decidimos del *Presupuesto*?\ndetalle", "Gastar menos.");
        begin(&root, ID, "¿Y ahora?").unwrap(); // se cerró la app antes de la respuesta
        let s = read(&root, ID).unwrap();
        assert_eq!((s.title.as_str(), s.exchanges.len()), ("¿Qué decidimos del *Presupuesto*?", 2));
        assert!(s.exchanges[1].answer.is_none());

        let found = |current: &str, q: &str| run(&root, current, "search_sessions", &json!({"query": q})).unwrap().unwrap();
        assert!(found("", "presupuesto menos").contains(ID));
        assert_eq!(found("", "presupuesto inexistente"), "[]");
        assert_eq!(found(ID, "presupuesto"), "[]"); // la actual ya la tiene a la vista
        assert!(run(&root, "", "read_session", &json!({"id": ID})).unwrap().unwrap().contains("AGENTE: Gastar menos."));
        assert!(run(&root, "", "read_note", &json!({})).is_none());

        for bad in ["../afuera", "", "a", "1/../../x", "1.x"] {
            assert!(read(&root, bad).is_err() && begin(&root, bad, "x").is_err() && delete(&root, bad).is_err(), "{bad}");
        }
        // No ensucia las versiones de las notas.
        assert!(git::changes(&root).unwrap().is_empty());
        delete(&root, ID).unwrap();
        assert!(list(&root).is_empty());
        restore(&root, ID).unwrap();
        assert_eq!(list(&root).len(), 1);
    }

    #[test]
    fn a_damaged_file_is_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let root = vault(dir.path(), "v");
        let path = file(&root, DIR, ID).unwrap();
        atomic_write(&path, "{roto").unwrap();
        assert!(begin(&root, ID, "hola").is_err() && list(&root).is_empty());
        assert_eq!(fs::read_to_string(path).unwrap(), "{roto");
    }

    #[test]
    fn two_computers_share_conversations_only_if_asked() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (vault(dir.path(), "A"), vault(dir.path(), "B"));
        let cloud_dir = dir.path().join("nube.git");
        let cloud_repo = git2::Repository::init_bare(&cloud_dir).unwrap();
        let url = cloud_dir.display().to_string();
        let uploaded = || cloud_repo.refname_to_id("refs/heads/geode-sesiones").ok();
        fs::write(a.join("n.md"), "nota").unwrap();
        git::commit(&a, "v1").unwrap();
        ask(&a, ID, "uno", "1");

        git::sync(&a, &url, "").unwrap();
        assert!(uploaded().is_none()); // apagado: no sale de la computadora
        set_cloud(&a, true).unwrap();
        git::sync(&a, &url, "").unwrap();
        let first = uploaded();
        assert!(first.is_some());
        git::sync(&a, &url, "").unwrap();
        assert_eq!(uploaded(), first); // sin cambios no sube nada

        // La otra computadora no las trae hasta activarlo, y ninguna ensucia las notas.
        git::sync(&b, &url, "").unwrap();
        assert!(list(&b).is_empty() && b.join("n.md").exists());
        set_cloud(&b, true).unwrap();
        git::sync(&b, &url, "").unwrap();
        assert_eq!(list(&b).len(), 1);
        assert_eq!(git::graph(&a, vec![]).unwrap()["branches"].as_array().unwrap().len(), 1);

        // La misma charla siguió en las dos: quedan las dos, en las dos.
        ask(&a, ID, "sigo en A", "a");
        ask(&b, ID, "sigo en B", "b");
        for root in [&a, &b, &a] {
            sync(root, &url, "").unwrap();
        }
        for root in [&a, &b] {
            let text: String = all(root).iter().map(|(_, s)| as_text(s)).collect();
            assert!(list(root).len() == 2 && text.contains("sigo en A") && text.contains("sigo en B"));
        }

        // Borrar viaja, y en cada computadora queda recuperable.
        delete(&a, ID).unwrap();
        sync(&a, &url, "").unwrap();
        sync(&b, &url, "").unwrap();
        assert_eq!((list(&a).len(), list(&b).len()), (1, 1));
        restore(&b, ID).unwrap();

        // Perder la carpeta entera, o la rama de la nube, no borra nada en ningún lado.
        fs::remove_dir_all(a.join(DIR)).unwrap();
        sync(&a, &url, "").unwrap();
        assert_eq!(list(&a).len(), 1);
        cloud_repo.find_reference("refs/heads/geode-sesiones").unwrap().delete().unwrap();
        sync(&b, &url, "").unwrap();
        assert_eq!(list(&b).len(), 2);
        assert!(uploaded().is_some());
    }
}
