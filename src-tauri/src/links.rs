//! Enlaces `[[Nota]]` (espejo de src/shared/links.ts). Las posiciones son bytes.

use crate::search::collate;
use regex::Regex;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::LazyLock;

#[derive(Debug, PartialEq)]
pub struct WikiLink {
    pub target: String,
    pub heading: Option<String>,
    pub alias: Option<String>,
    pub embed: bool,
    pub range: Range<usize>,
}

/// Reemplaza el código (cercado y en línea) por espacios, conservando cada posición y
/// los saltos: un `[[x]]` dentro de código no es un enlace.
pub fn mask_code(text: &str) -> String {
    let mut out = text.as_bytes().to_vec();
    let blank = |out: &mut Vec<u8>, r: Range<usize>| out[r].iter_mut().filter(|b| **b != b'\n').for_each(|b| *b = b' ');
    // Bloques: de una línea que abre con ``` o ~~~ hasta la que cierra (o el final).
    let mut open: Option<(usize, &str)> = None;
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let end = at + line.trim_end_matches('\n').len();
        match open {
            Some((start, fence)) if line.starts_with(fence) => {
                blank(&mut out, start..end);
                open = None;
            }
            None if line.ends_with('\n') => {
                open = ["```", "~~~"].into_iter().find(|f| line.starts_with(f)).map(|f| (at, f));
            }
            _ => {}
        }
        at += line.len();
    }
    if let Some((start, _)) = open {
        blank(&mut out, start..text.len());
    }
    // En línea: la misma cantidad de ` de los dos lados, dentro de un renglón.
    let run = |out: &[u8], from: usize| out[from..].iter().take_while(|b| **b == b'`').count();
    let mut i = 0;
    while i < out.len() {
        let n = run(&out, i);
        if n == 0 {
            i += 1;
            continue;
        }
        let body = i + n;
        let close = body + out[body..].iter().take_while(|b| !matches!(**b, b'`' | b'\n')).count();
        let m = run(&out, close).min(n);
        if m == 0 || close == body {
            i = body;
            continue;
        }
        blank(&mut out, i + n - m..close + m);
        i = close + m;
    }
    // Solo se pisaron bytes por espacios, de a caracteres enteros: sigue siendo UTF-8.
    String::from_utf8(out).unwrap_or_else(|_| text.into())
}

pub fn parse_wikilinks(text: &str) -> Vec<WikiLink> {
    static LINK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(!?)\[\[([^\[\]\n|#]*)(#[^\[\]\n|]*)?(\|[^\[\]\n]*)?\]\]").unwrap());
    let link = |c: regex::Captures| WikiLink {
        target: c[2].trim().into(),
        heading: c.get(3).map(|h| h.as_str()[1..].trim().into()),
        alias: c.get(4).map(|a| a.as_str()[1..].into()),
        embed: &c[1] == "!",
        range: c.get(0).unwrap().range(),
    };
    LINK.captures_iter(&mask_code(text)).map(link).collect()
}

pub fn base_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or_default()
}
pub fn dir_name(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |p| p.0)
}
pub fn is_note_path(path: &str) -> bool {
    path.to_lowercase().ends_with(".md")
}
fn without_md(path: &str) -> &str {
    if is_note_path(path) { &path[..path.len() - 3] } else { path }
}
pub fn display_name(path: &str) -> &str {
    without_md(base_name(path))
}
fn has_extension(target: &str) -> bool {
    base_name(target).rsplit_once('.').is_some_and(|(_, e)| !e.is_empty() && !e.contains(char::is_whitespace))
}

/// Los archivos del cuaderno, listos para resolver enlaces contra ellos.
pub struct Files<'a> {
    paths: &'a [String],
    exact: HashMap<String, &'a str>,
    by_name: HashMap<String, Vec<&'a str>>,
}

impl<'a> Files<'a> {
    pub fn new(paths: &'a [String]) -> Self {
        let mut by_name: HashMap<String, Vec<&str>> = HashMap::new();
        for p in paths {
            by_name.entry(base_name(p).to_lowercase()).or_default().push(p);
        }
        Self { paths, exact: paths.iter().map(|p| (p.to_lowercase(), p.as_str())).collect(), by_name }
    }

    /// Archivo al que apunta un enlace, como lo resuelve Obsidian. `None` si no existe.
    pub fn resolve(&self, target: &str, from: Option<&str>) -> Option<&'a str> {
        let clean = target.trim().replace('\\', "/");
        let clean = clean.strip_prefix("./").unwrap_or(&clean).trim_start_matches('/').to_lowercase();
        if target.trim().is_empty() {
            return None;
        }
        // Un punto no siempre es una extensión ("Plan v1.0"): si no existe tal cual, se prueba como nota.
        let as_note = format!("{clean}.md");
        if has_extension(&clean) { self.key(&clean, from).or_else(|| self.key(&as_note, from)) } else { self.key(&as_note, from) }
    }

    fn key(&self, key: &str, from: Option<&str>) -> Option<&'a str> {
        let dir = from.map(dir_name);
        if !key.contains('/') {
            return best(self.by_name.get(key)?, dir);
        }
        if let Some(p) = self.exact.get(key) {
            return Some(p);
        }
        if let Some(dir) = dir.filter(|d| !d.is_empty()) {
            let mut out: Vec<&str> = vec![];
            let full = format!("{dir}/{key}");
            for seg in full.split('/') {
                match seg {
                    "" | "." => {}
                    ".." => drop(out.pop()),
                    s => out.push(s),
                }
            }
            if let Some(p) = self.exact.get(&out.join("/").to_lowercase()) {
                return Some(p);
            }
        }
        let suffix = format!("/{key}");
        best(&self.paths.iter().map(String::as_str).filter(|p| p.to_lowercase().ends_with(&suffix)).collect::<Vec<_>>(), dir)
    }

    /// Texto más corto que enlaza a `path` sin ambigüedad.
    pub fn link_text<'b>(&self, path: &'b str) -> &'b str {
        let unique = self.by_name.get(&base_name(path).to_lowercase()).is_none_or(|v| v.len() < 2);
        without_md(if unique { base_name(path) } else { path })
    }
}

/// Entre homónimos: el de la misma carpeta; si no, el de ruta más corta.
fn best<'a>(candidates: &[&'a str], dir: Option<&str>) -> Option<&'a str> {
    let same = candidates.iter().find(|c| Some(dir_name(c)) == dir);
    let len = |p: &str| p.chars().count();
    same.or_else(|| candidates.iter().min_by(|a, b| len(a).cmp(&len(b)).then_with(|| collate(a, b)))).copied()
}

/// Reescribe los enlaces de una nota hacia archivos que cambiaron de ruta (`renames`: vieja
/// → nueva). Conserva `#título`, `|alias` y `!`. `None` si no cambió ninguno.
pub fn rewrite_links(text: &str, note: &str, renames: &HashMap<String, String>, old: &Files, new: &Files) -> Option<String> {
    let mut out = String::new();
    let mut last = 0;
    for link in parse_wikilinks(text) {
        let Some(dest) = old.resolve(&link.target, Some(note)).and_then(|p| renames.get(p)) else { continue };
        // Si el enlace usaba ruta se mantiene con ruta; si no, el nombre más corto.
        let target = match link.target.contains('/') {
            true if is_note_path(&link.target) => dest,
            true => without_md(dest),
            false => new.link_text(dest),
        };
        if target == link.target {
            continue;
        }
        out += &text[last..link.range.start];
        out += &format!("{}[[{target}", if link.embed { "!" } else { "" });
        link.heading.iter().for_each(|h| out += &format!("#{h}"));
        link.alias.iter().for_each(|a| out += &format!("|{a}"));
        out += "]]";
        last = link.range.end;
    }
    (last > 0).then(|| out + &text[last..])
}

pub fn line_of(text: &str, offset: usize) -> usize {
    text.as_bytes()[..offset].iter().filter(|b| **b == b'\n').count()
}

/// Quita lo que no puede ir en un `[[enlace]]` ni en un nombre de archivo. "" si no queda nada.
pub fn link_target_from_selection(sel: &str, max: usize) -> String {
    let text = sel.trim();
    if text.contains('\n') {
        return String::new();
    }
    let clean: String = text.chars().map(|c| if r##"[]|#^<>:"?*\/`"##.contains(c) { ' ' } else { c }).collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    clean.trim_end_matches(['.', ' ']).chars().take(max).collect::<String>().trim().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(p: &[&str]) -> Vec<String> {
        p.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn code_is_not_a_link() {
        let text = "ñ [[a]]\n```js\n[[b]]\n```\n`[[c]]` ``x ` [[d]]`` [[e#T|al]] ![[f.png]]\n~~~\n[[g]]";
        let targets: Vec<_> = parse_wikilinks(text).into_iter().map(|l| (text[l.range].to_string(), l.target)).collect();
        let t = |i: usize| targets[i].1.as_str();
        assert_eq!((t(0), t(targets.len() - 2), t(targets.len() - 1)), ("a", "e", "f.png"));
        assert_eq!(targets[targets.len() - 2].0, "[[e#T|al]]");
        assert!(targets.iter().all(|x| !["b", "c", "g"].contains(&x.1.as_str())));
        assert_eq!(mask_code("á`ñ`é").len(), "á`ñ`é".len());
    }

    #[test]
    fn resolves_like_obsidian() {
        let p = paths(&["Idea.md", "a/Idea.md", "a/b/Plan v1.0.md", "a/foto.png"]);
        let f = Files::new(&p);
        assert_eq!(f.resolve("idea", Some("a/x.md")), Some("a/Idea.md"));
        assert_eq!(f.resolve("Idea", None), Some("Idea.md"));
        assert_eq!(f.resolve("Plan v1.0", None), Some("a/b/Plan v1.0.md"));
        assert_eq!(f.resolve("b/plan v1.0", None), Some("a/b/Plan v1.0.md"));
        assert_eq!(f.resolve("../foto.png", Some("a/b/x.md")), Some("a/foto.png"));
        assert_eq!(f.resolve("nada", None), None);
    }

    #[test]
    fn rewrites_only_what_moved() {
        let (old, new) = (paths(&["A.md", "B.md", "n.md"]), paths(&["z/C.md", "B.md", "n.md"]));
        let renames = HashMap::from([("A.md".to_string(), "z/C.md".to_string())]);
        let go = |t: &str| rewrite_links(t, "n.md", &renames, &Files::new(&old), &Files::new(&new));
        assert_eq!(go("[[A#t|x]] [[B]] ![[a]] `[[A]]`").as_deref(), Some("[[C#t|x]] [[B]] ![[C]] `[[A]]`"));
        assert_eq!(go("[[B]]"), None);
    }
}
