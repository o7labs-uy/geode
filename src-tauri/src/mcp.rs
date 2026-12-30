//! El cuaderno como memoria de una IA: servidor MCP por stdio (JSON-RPC, un mensaje por
//! línea) y las mismas herramientas para el agente de la app.
//!
//! Reglas: un escritor a la vez (el candado del cuaderno, compartido con la app); para
//! sobrescribir hay que haber leído la última versión; lo que la persona tenía sin versionar
//! se versiona antes; cada cambio es una versión con autor propio; no hay borrar.
//!
//! stdout es SOLO del protocolo: cualquier aviso va a stderr.

use crate::fsx::{atomic_write, inside, now_ms, relative, with_lock};
use crate::git::{self, Author};
use crate::links::{Files, display_name, is_note_path, line_of, parse_wikilinks, rewrite_links};
use crate::obsidian::{extract_tags, tag_matches};
use crate::search::{collate, fold, fold_query, search_text};
use crate::vault::Vault;
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

const PROTOCOLS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];
/// Tope de lo que se devuelve de una nota: protege el contexto del modelo.
const MAX_READ: usize = 200_000;
const ARCHIVE: &str = "Archivo";

/// Definición de las herramientas (nombre, descripción, esquema), tal como se publican.
pub fn tools() -> &'static [Value] {
    static TOOLS: std::sync::LazyLock<Vec<Value>> =
        std::sync::LazyLock::new(|| serde_json::from_str(include_str!("prompts/tools.json")).expect("tools.json"));
    &TOOLS
}

fn clip(text: &str, max: usize) -> String {
    text.trim().chars().take(max).collect()
}
fn line_at(text: &str, line: usize) -> String {
    clip(text.lines().nth(line).unwrap_or_default(), 200)
}

pub struct Memory {
    vault: Vault,
    pub author: Author,
}

impl Memory {
    pub fn open(root: &Path) -> Result<Self> {
        let vault = Vault::open(root)?;
        git::ensure_repo(&vault.root)?;
        Ok(Self { vault, author: Author { name: "IA (MCP)".into(), email: "ia@geode.local".into() } })
    }
    fn root(&self) -> &Path {
        &self.vault.root
    }
    fn abs(&self, rel: &str) -> PathBuf {
        self.root().join(rel)
    }

    /// Ruta relativa válida: dentro del cuaderno, fuera de las carpetas internas y, si es de
    /// una nota, con `.md`.
    fn path(&self, raw: &str, note: bool) -> Result<String> {
        if raw.trim().is_empty() {
            bail!("Falta la ruta de la nota");
        }
        let mut rel = raw.trim().replace('\\', "/").trim_start_matches('/').to_string();
        if note && !is_note_path(&rel) {
            rel += ".md";
        }
        let abs = inside(self.root(), &rel).filter(|p| p != self.root()).ok_or_else(|| anyhow!("Ruta fuera de la bóveda: {raw}"))?;
        let rel = relative(self.root(), &abs);
        if rel.split('/').any(|p| p.starts_with('.') || p == "node_modules") {
            bail!("Ruta no permitida: {raw}");
        }
        Ok(rel)
    }
    fn read(&self, rel: &str) -> Result<Option<String>> {
        match fs::read(self.abs(rel)) {
            Ok(raw) => Ok(Some(String::from_utf8_lossy(&raw).into_owned())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
    fn files(&self) -> Result<Vec<String>> {
        let mut all = self.vault.list_files()?;
        all.sort_by(|a, b| collate(a, b));
        Ok(all)
    }
    fn list_notes(&self, folder: &str) -> Result<Vec<String>> {
        let under = if folder.trim().is_empty() { String::new() } else { self.path(folder, false)? + "/" };
        Ok(self.files()?.into_iter().filter(|p| is_note_path(p) && p.starts_with(&under)).collect())
    }
    fn notes(&self) -> Result<Vec<(String, String)>> {
        let read = |p: String| self.read(&p).ok().flatten().map(|text| (p, text));
        Ok(self.list_notes("")?.into_iter().filter_map(read).collect())
    }

    fn read_note(&self, path: &str) -> Result<Value> {
        let rel = self.path(path, true)?;
        let content = self.read(&rel)?.ok_or_else(|| anyhow!("No existe la nota: {rel}"))?;
        let version = git::blob_oid(&content);
        let end = content.char_indices().nth(MAX_READ).map(|(i, _)| i);
        Ok(json!({"path": rel, "content": &content[..end.unwrap_or(content.len())], "version": version, "truncated": end.is_some()}))
    }

    /// Notas con TODAS las palabras, en el nombre o en el texto.
    fn search(&self, query: &str, limit: usize) -> Result<Vec<Value>> {
        let query = query.trim();
        let mut hits: Vec<(usize, String, Vec<(usize, String)>)> = vec![];
        if query.strip_prefix('#').is_some_and(|q| !q.is_empty() && !q.contains(|c: char| c == '#' || c.is_whitespace())) {
            for (path, text) in self.notes()? {
                let tagged = text.lines().position(|l| l.starts_with("tag") && l.contains(':')).unwrap_or(0);
                let lines: BTreeSet<usize> =
                    extract_tags(&text).iter().filter(|h| tag_matches(&h.tag, query)).map(|h| h.line.unwrap_or(tagged)).collect();
                if !lines.is_empty() {
                    let matches = lines.into_iter().map(|l| (l + 1, line_at(&text, l))).collect::<Vec<_>>();
                    hits.push((matches.len(), path, matches));
                }
            }
        } else {
            let folded = fold_query(query);
            let terms: Vec<&str> = folded.split_whitespace().collect();
            if terms.is_empty() {
                return Ok(vec![]);
            }
            for (path, text) in self.notes()? {
                let (name, body) = (fold(&path), fold(&text));
                if !terms.iter().all(|t| name.contains(t) || body.contains(t)) {
                    continue;
                }
                let mut lines = BTreeMap::new();
                for m in terms.iter().flat_map(|t| search_text(&text, t, 5)) {
                    lines.entry(m.line + 1).or_insert_with(|| format!("{}{}{}", m.before, m.text, m.after).trim().to_string());
                }
                let score = terms.iter().filter(|t| name.contains(**t)).count() * 100 + lines.len();
                hits.push((score, path, lines.into_iter().take(8).collect()));
            }
        }
        hits.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| collate(&a.1, &b.1)));
        let hit = |(_, path, lines): (usize, String, Vec<(usize, String)>)| {
            let matches: Vec<_> = lines.into_iter().map(|(line, text)| json!({"line": line, "text": text})).collect();
            json!({"path": path, "title": display_name(&path), "matches": matches})
        };
        Ok(hits.into_iter().take(limit.clamp(1, 100)).map(hit).collect())
    }

    fn tags(&self) -> Result<Vec<Value>> {
        let mut counts: BTreeMap<String, (String, usize)> = BTreeMap::new();
        for (_, text) in self.notes()? {
            let own: BTreeMap<String, String> = extract_tags(&text).into_iter().map(|h| (h.tag.to_lowercase(), h.tag)).collect();
            for (key, tag) in own {
                counts.entry(key).or_insert((tag, 0)).1 += 1;
            }
        }
        let mut all: Vec<_> = counts.into_values().collect();
        all.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| collate(&a.0, &b.0)));
        Ok(all.into_iter().map(|(tag, notes)| json!({"tag": tag, "notes": notes})).collect())
    }

    fn backlinks(&self, path: &str) -> Result<Vec<Value>> {
        let target = self.path(path, true)?;
        if self.read(&target)?.is_none() {
            bail!("No existe la nota: {target}");
        }
        let paths = self.files()?;
        let files = Files::new(&paths);
        let mut out = vec![];
        for (p, text) in self.notes()? {
            if p == target {
                continue;
            }
            let lines: BTreeSet<usize> = parse_wikilinks(&text)
                .iter()
                .filter(|l| files.resolve(&l.target, Some(&p)) == Some(target.as_str()))
                .map(|l| line_of(&text, l.range.start))
                .collect();
            out.extend(lines.into_iter().map(|l| json!({"path": p, "line": l + 1, "context": line_at(&text, l)})));
        }
        Ok(out)
    }

    /// Avisa a la app abierta, que sondea este archivo.
    fn notify(&self, paths: Vec<String>, commit: &str) {
        let note = json!({"at": now_ms(), "paths": paths, "commit": commit, "author": self.author.name});
        let _ = atomic_write(&self.root().join(".geode/external-change.json"), note.to_string());
    }
    fn commit(&self, paths: &[String], title: &str) -> Result<Option<String>> {
        let author = Author { name: self.author.name.clone(), email: self.author.email.clone() };
        git::commit_paths(self.root(), paths, &format!("IA: {title}"), Some(author))
    }

    /// Mueve o renombra una nota o carpeta y actualiza los enlaces, en una sola versión.
    fn move_to(&self, from: &str, to: &str, summary: Option<&str>, verb: &str) -> Result<Value> {
        with_lock(self.root(), "geode:mcp", || {
            let folder = self.path(from, false)?;
            let is_dir = self.abs(&folder).is_dir();
            let from = if is_dir { folder } else { self.path(from, true)? };
            let to = self.path(to, !is_dir)?;
            if from == to {
                bail!("El origen y el destino son la misma ruta");
            }
            if is_dir && format!("{to}/").starts_with(&format!("{from}/")) {
                bail!("No se puede mover una carpeta dentro de sí misma");
            }
            if !self.abs(&from).exists() {
                bail!("No existe: {from}");
            }
            if self.abs(&to).exists() {
                bail!("Ya existe: {to}. Elegí otro nombre; nunca se pisa nada.");
            }

            let old_paths = self.files()?;
            let under = format!("{from}/");
            let renames: HashMap<String, String> = if is_dir {
                old_paths.iter().filter(|p| p.starts_with(&under)).map(|p| (p.clone(), format!("{to}{}", &p[from.len()..]))).collect()
            } else {
                HashMap::from([(from.clone(), to.clone())])
            };
            let new_path = |p: &String| renames.get(p).unwrap_or(p).clone();
            let new_paths: Vec<String> = old_paths.iter().map(new_path).collect();
            let (old, new) = (Files::new(&old_paths), Files::new(&new_paths));
            // Todo se decide antes de tocar el disco.
            let plan: Vec<(String, String)> = self
                .notes()?
                .into_iter()
                .filter_map(|(p, text)| Some((p.clone(), rewrite_links(&text, &p, &renames, &old, &new)?)))
                .collect();

            let before: Vec<String> = renames.keys().chain(plan.iter().map(|p| &p.0)).cloned().collect();
            git::commit_paths(self.root(), &before, "Cambios sin guardar antes de la reorganización de la IA", None)?;

            if let Some(parent) = self.abs(&to).parent() {
                fs::create_dir_all(parent)?;
            }
            fs::rename(self.abs(&from), self.abs(&to))?;
            let updated: Vec<String> = plan.iter().map(|(p, _)| new_path(p)).collect();
            for (path, (_, text)) in updated.iter().zip(&plan) {
                atomic_write(&self.abs(path), text)?;
            }
            if !is_dir {
                // Las carpetas que quedaron vacías se van; `remove_dir` falla con las otras.
                let mut dir = Path::new(&from).parent();
                while let Some(d) = dir.filter(|d| !d.as_os_str().is_empty()) {
                    if fs::remove_dir(self.root().join(d)).is_err() {
                        break;
                    }
                    dir = d.parent();
                }
            }
            let changed: Vec<String> = renames.iter().flat_map(|(a, b)| [a, b]).chain(&updated).cloned().collect();
            let title = title_or(summary, || format!("{verb} {} a {to}", display_name(&from)));
            let commit = self.commit(&changed, &title)?;
            if let Some(oid) = &commit {
                self.notify(renames.values().chain(&updated).cloned().collect(), oid);
            }
            Ok(json!({"from": from, "to": to, "moved": renames.len(), "linksUpdatedIn": updated, "commit": commit}))
        })
    }

    fn archive(&self, path: &str, summary: Option<&str>) -> Result<Value> {
        let folder = self.path(path, false)?;
        let is_dir = self.abs(&folder).is_dir();
        let rel = if is_dir { folder } else { self.path(path, true)? };
        if rel == ARCHIVE || rel.starts_with(&format!("{ARCHIVE}/")) {
            bail!("Ya está archivada");
        }
        let (stem, ext) = if is_dir { (rel.as_str(), "") } else { rel.split_at(rel.len() - 3) };
        let name = |n: usize| if n == 1 { format!("{ARCHIVE}/{stem}{ext}") } else { format!("{ARCHIVE}/{stem} {n}{ext}") };
        let target = (1..).map(name).find(|p| !self.abs(p).exists()).unwrap();
        self.move_to(&rel, &target, summary, "Archivó")
    }

    /// Núcleo de toda escritura: `change` recibe el texto actual y su versión, y decide el nuevo.
    fn mutate(
        &self,
        path: &str,
        summary: Option<&str>,
        verb: &str,
        change: impl FnOnce(Option<(&str, &str)>) -> Result<String>,
    ) -> Result<Value> {
        let rel = self.path(path, true)?;
        with_lock(self.root(), "geode:mcp", || {
            let current = self.read(&rel)?;
            let version = current.as_ref().map(git::blob_oid);
            let next = change(current.as_deref().zip(version.as_deref()))?;
            let next_version = git::blob_oid(&next);
            let result = |commit: Option<&str>| {
                json!({"path": rel, "version": next_version, "commit": commit, "created": current.is_none()})
            };
            if current.as_deref() == Some(&next) {
                return Ok(result(None));
            }
            let only = [rel.clone()];
            // Lo que la persona tenía sin versionar en esta nota va primero a la historia.
            if current.is_some() && version != git::head_blob_oid(self.root(), &rel) {
                git::commit_paths(self.root(), &only, "Cambios sin guardar antes de la edición de la IA", None)?;
            }
            atomic_write(&self.abs(&rel), &next)?;
            let title = title_or(summary, || format!("{verb} {}", display_name(&rel)));
            let commit = self.commit(&only, &title)?;
            if let Some(oid) = &commit {
                self.notify(only.into(), oid);
            }
            Ok(result(commit.as_deref()))
        })
    }

    pub fn write_note(&self, path: &str, content: &str, expected: Option<&str>, summary: Option<&str>) -> Result<Value> {
        self.mutate(path, summary, "Actualizó", |current| {
            match (current, expected) {
                (Some((_, v)), None) => bail!("La nota ya existe (versión {v}). Leela con read_note y pasá su \"version\" como expected_version para sobrescribirla, o usá edit_note / append_note."),
                (Some((_, v)), Some(e)) if v != e => bail!("La nota cambió desde que la leíste (versión actual {v}). Volvé a leerla con read_note y reintentá sobre el contenido nuevo."),
                (None, Some(_)) => bail!("La nota ya no existe (fue movida o borrada). Volvé a buscarla."),
                _ => Ok(content.into()),
            }
        })
    }
    fn edit_note(&self, path: &str, old: &str, new: &str, summary: Option<&str>) -> Result<Value> {
        if old.is_empty() {
            bail!("Falta old_text");
        }
        self.mutate(path, summary, "Editó", |current| {
            let (text, _) = current.ok_or_else(|| anyhow!("No existe la nota; creala con write_note"))?;
            let at = text.find(old).ok_or_else(|| anyhow!("old_text no aparece en la nota (¿cambió?). Leela de nuevo con read_note."))?;
            if text.rfind(old) != Some(at) {
                bail!("old_text aparece más de una vez; incluí más contexto para que sea único.");
            }
            Ok(format!("{}{new}{}", &text[..at], &text[at + old.len()..]))
        })
    }
    pub fn append_note(&self, path: &str, text: &str, summary: Option<&str>) -> Result<Value> {
        if text.trim().is_empty() {
            bail!("Falta el texto a agregar");
        }
        self.mutate(path, summary, "Agregó a", |current| {
            let before = current.map_or("", |c| c.0).trim_end();
            let gap = if before.is_empty() { "" } else { "\n\n" };
            Ok(format!("{before}{gap}{}\n", text.trim_end()))
        })
    }

    fn call(&self, tool: &str, a: &Value) -> Result<Value> {
        let s = |key: &str| a[key].as_str();
        let req = |key: &str| s(key).unwrap_or_default();
        let must = |key: &str| s(key).ok_or_else(|| anyhow!("Falta {key}"));
        let limit = || a["limit"].as_f64().map_or(20, |n| n.max(1.) as usize);
        Ok(match tool {
            "list_notes" => {
                let notes = self.list_notes(req("folder"))?;
                json!({"count": notes.len(), "notes": notes})
            }
            "search_notes" => json!({"results": self.search(req("query"), limit())?}),
            "read_note" => self.read_note(req("path"))?,
            "write_note" => self.write_note(req("path"), must("content")?, s("expected_version").filter(|v| !v.is_empty()), s("summary"))?,
            "edit_note" => self.edit_note(req("path"), must("old_text")?, must("new_text")?, s("summary"))?,
            "append_note" => self.append_note(req("path"), must("text")?, s("summary"))?,
            "move_note" => self.move_to(req("from"), req("to"), s("summary"), "Movió")?,
            "archive_note" => self.archive(req("path"), s("summary"))?,
            "list_tags" => json!({"tags": self.tags()?}),
            "backlinks" => json!({"backlinks": self.backlinks(req("path"))?}),
            "note_history" => {
                let all = git::note_history(self.root(), &self.path(req("path"), true)?)?;
                let version = |v: &Value| {
                    let date = chrono::DateTime::from_timestamp_millis(v["timestamp"].as_i64().unwrap_or(0)).unwrap_or_default();
                    let date = date.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
                    json!({"commit": v["oid"], "message": v["message"], "author": v["author"], "date": date})
                };
                json!({"versions": all.iter().rev().take(limit().min(200)).map(version).collect::<Vec<_>>()})
            }
            "read_note_version" => {
                let (rel, commit) = (self.path(req("path"), true)?, req("commit"));
                if commit.len() != 40 || !commit.chars().all(|c| c.is_ascii_hexdigit()) {
                    bail!("commit inválido");
                }
                let content = git::read_at(self.root(), commit, &rel).ok().flatten();
                json!({"content": content.ok_or_else(|| anyhow!("La nota {rel} no existe en la versión {commit}"))?})
            }
            _ => bail!("Herramienta desconocida: {tool}"),
        })
    }
    /// Resultado de una herramienta como texto. `Err` vuelve al modelo para que se corrija.
    pub fn run(&self, tool: &str, args: &Value) -> std::result::Result<String, String> {
        let out = self.call(tool, args).map_err(|e| e.to_string())?;
        serde_json::to_string_pretty(&out).map_err(|e| e.to_string())
    }
}

fn title_or(summary: Option<&str>, default: impl FnOnce() -> String) -> String {
    summary.map(str::trim).filter(|s| !s.is_empty()).map_or_else(default, Into::into)
}

/// "claude-code" → "Claude Code".
fn pretty(name: &str) -> String {
    let cap = |w: &str| w.chars().next().map(|c| c.to_uppercase().chain(w.chars().skip(1)).collect::<String>());
    clip(&name.split(['-', '_', ' ']).filter_map(cap).collect::<Vec<_>>().join(" "), 40)
}

/// Atiende un mensaje. `None` para las notificaciones, que no llevan respuesta.
fn handle(memory: &mut Memory, msg: &Value) -> Option<Value> {
    let id = msg.get("id")?.clone();
    let p = &msg["params"];
    let result = match msg["method"].as_str().unwrap_or_default() {
        "initialize" => {
            if let Some(name) = p["clientInfo"]["name"].as_str().filter(|n| !n.is_empty()) {
                memory.author.name = format!("{} (IA)", pretty(name));
            }
            let asked = p["protocolVersion"].as_str().unwrap_or_default();
            Ok(json!({
                "protocolVersion": PROTOCOLS.iter().find(|v| **v == asked).unwrap_or(&PROTOCOLS[0]),
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": "geode", "title": "Geode", "version": env!("CARGO_PKG_VERSION")},
                "instructions": include_str!("prompts/mcp.txt"),
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": tools()})),
        "tools/call" => {
            let name = p["name"].as_str().unwrap_or_default();
            if tools().iter().any(|t| t["name"] == name) {
                let out = memory.run(name, &p["arguments"]);
                let failed = out.is_err();
                let text = out.unwrap_or_else(|e| e);
                Ok(json!({"content": [{"type": "text", "text": text}], "isError": failed}))
            } else {
                Err((-32602, format!("Herramienta desconocida: {name}")))
            }
        }
        m => Err((-32601, format!("Método no soportado: {m}"))),
    };
    Some(match result {
        Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
        Err((code, message)) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}),
    })
}

/// `geode mcp --vault <carpeta>`: lo lanza el cliente (Claude Code, Cursor…), no la app.
pub fn serve(root: &Path) -> Result<()> {
    use std::io::{BufRead, Write};
    let mut memory = Memory::open(root)?;
    eprintln!("[mcp] Geode sirviendo la bóveda {}", memory.root().display());
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let answer = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => handle(&mut memory, &msg),
            Err(_) => Some(json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "JSON inválido"}})),
        };
        if let Some(answer) = answer {
            let mut out = std::io::stdout().lock();
            writeln!(out, "{answer}")?;
            out.flush()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory() -> (tempfile::TempDir, Memory) {
        let dir = tempfile::tempdir().unwrap();
        let m = Memory::open(dir.path()).unwrap();
        (dir, m)
    }

    #[test]
    fn never_overwrites_what_it_did_not_read() {
        let (dir, m) = memory();
        let made = m.write_note("ideas", "uno\n", None, Some("Creó ideas")).unwrap();
        assert!(m.write_note("ideas.md", "pisado", None, None).is_err());
        fs::write(dir.path().join("ideas.md"), "uno, editado por mí\n").unwrap();
        assert!(m.write_note("ideas.md", "pisado", made["version"].as_str(), None).is_err());
        // Lo que la persona no había versionado queda en la historia, antes de lo de la IA.
        m.append_note("ideas.md", "dos", None).unwrap();
        assert_eq!(fs::read_to_string(dir.path().join("ideas.md")).unwrap(), "uno, editado por mí\n\ndos\n");
        let history = git::note_history(dir.path(), "ideas.md").unwrap();
        let authors: Vec<_> = history.iter().map(|v| v["author"].as_str().unwrap() == "IA (MCP)").collect();
        assert_eq!(authors, [true, false, true]);
        assert!(dir.path().join(".geode/external-change.json").exists());
    }

    #[test]
    fn paths_and_edits_are_checked() {
        let (_dir, m) = memory();
        for bad in ["../afuera.md", ".git/config", ".geode/x", "", "a/.oculta/b.md"] {
            assert!(m.write_note(bad, "x", None, None).is_err(), "{bad}");
        }
        m.write_note("a.md", "sol sol luna", None, None).unwrap();
        assert!(m.edit_note("a", "sol", "x", None).is_err()); // aparece dos veces
        m.edit_note("a", "luna", "mar", None).unwrap();
        assert_eq!(m.read_note("a").unwrap()["content"], "sol sol mar");
    }

    #[test]
    fn moving_updates_links_and_archiving_never_loses() {
        let (dir, m) = memory();
        m.write_note("viejo/plan.md", "# Plan #obra", None, None).unwrap();
        m.write_note("indice.md", "ver [[viejo/plan]]", None, None).unwrap();
        let moved = m.move_to("viejo/plan.md", "nuevo/plan.md", None, "Movió").unwrap();
        assert_eq!(moved["linksUpdatedIn"], json!(["indice.md"]));
        assert!(m.read("indice.md").unwrap().unwrap().contains("nuevo/plan") && !dir.path().join("viejo").exists());
        assert_eq!(m.backlinks("nuevo/plan").unwrap()[0]["path"], "indice.md");
        m.archive("nuevo/plan.md", None).unwrap();
        m.write_note("nuevo/plan.md", "otro", None, None).unwrap();
        assert_eq!(m.archive("nuevo/plan.md", None).unwrap()["to"], "Archivo/nuevo/plan 2.md");
        assert_eq!(m.search("#obra", 20).unwrap().len(), 1);
        assert_eq!(m.search("PLAN obra", 20).unwrap()[0]["path"], "Archivo/nuevo/plan.md");
    }

    #[test]
    fn speaks_the_protocol() {
        let (_dir, mut m) = memory();
        let mut call = |method: &str, params: Value| handle(&mut m, &json!({"jsonrpc": "2.0", "id": 7, "method": method, "params": params})).unwrap();
        let hello = call("initialize", json!({"protocolVersion": "2025-03-26", "clientInfo": {"name": "claude-code"}}));
        assert_eq!(hello["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(call("tools/list", json!({}))["result"]["tools"].as_array().unwrap().len(), 12);
        let made = call("tools/call", json!({"name": "write_note", "arguments": {"path": "x", "content": "hola"}}));
        assert_eq!(made["result"]["isError"], false);
        let history = call("tools/call", json!({"name": "note_history", "arguments": {"path": "x"}}));
        assert!(history["result"]["content"][0]["text"].as_str().unwrap().contains("Claude Code (IA)"));
        assert_eq!(call("tools/call", json!({"name": "borrar"}))["error"]["code"], -32602);
        assert_eq!(call("tools/call", json!({"name": "read_note", "arguments": {}}))["result"]["isError"], true);
        assert!(handle(&mut m, &json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).is_none());
    }
}
