//! Propiedades (frontmatter) y etiquetas (espejo de src/shared/obsidian.ts). Acá solo se
//! leen: editarlas es cosa de la interfaz.

use crate::links::mask_code;
use regex::Regex;
use std::sync::LazyLock;
use yaml_rust2::{Yaml, YamlLoader};

#[derive(Debug, Clone, PartialEq)]
pub enum Prop {
    Null,
    Bool(bool),
    Text(String),
    List(Vec<String>),
}

/// Bloque `---\n…\n---` del principio: su YAML y dónde termina.
pub fn split_frontmatter(text: &str) -> Option<(&str, usize)> {
    static FM: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\A---[ \t]*\r?\n([\s\S]*?)\r?\n?(?:---|\.\.\.)[ \t]*(?:\r?\n|\z)").unwrap());
    let c = FM.captures(text)?;
    Some((c.get(1)?.as_str(), c.get(0)?.end()))
}

fn scalar(y: &Yaml) -> Option<String> {
    Some(match y {
        Yaml::String(s) => s.clone(),
        Yaml::Integer(i) => i.to_string(),
        Yaml::Real(r) => r.parse::<f64>().map_or_else(|_| r.clone(), |n| n.to_string()),
        Yaml::Boolean(b) => b.to_string(),
        _ => return None,
    })
}

/// Propiedades de una nota (ninguna si el YAML no es válido).
pub fn read_properties(text: &str) -> Vec<(String, Prop)> {
    let Some((yaml, _)) = split_frontmatter(text) else { return vec![] };
    let docs = YamlLoader::load_from_str(yaml).unwrap_or_default();
    let Some(map) = docs.first().and_then(Yaml::as_hash) else { return vec![] };
    let value = |y: &Yaml| match y {
        Yaml::Boolean(b) => Prop::Bool(*b),
        Yaml::Array(a) => Prop::List(a.iter().map(|x| scalar(x).unwrap_or_default()).collect()),
        y => scalar(y).map_or(Prop::Null, Prop::Text),
    };
    map.iter().map(|(k, v)| (scalar(k).unwrap_or_default(), value(v))).collect()
}

/// `#1e1e1e` o `color: #fff` son colores, no etiquetas.
fn is_color_like(tag: &str, before: &str) -> bool {
    static VALUE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"[:=]\s*["']?$"#).unwrap());
    matches!(tag.len(), 3 | 4 | 6 | 8)
        && tag.bytes().all(|b| b.is_ascii_hexdigit())
        && (tag.bytes().any(|b| b.is_ascii_digit()) || VALUE.is_match(before))
}

/// Etiquetas de una línea sin código, con el byte donde empieza cada una.
fn find_tags(line: &str) -> Vec<(String, usize)> {
    static HTML: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[a-zA-Z/!][^>]*>").unwrap());
    static TAG: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(^|[\s(])#([\p{L}\p{N}_\-/]*[\p{L}_\-/][\p{L}\p{N}_\-/]*)").unwrap());
    let clean = HTML.replace_all(line, |c: &regex::Captures| " ".repeat(c[0].len()));
    TAG.captures_iter(&clean)
        .filter_map(|c| {
            let from = c.get(2)?.start() - 1;
            let tag = c[2].trim_end_matches('/');
            (!is_color_like(tag, &clean[..from])).then(|| (tag.to_string(), from))
        })
        .collect()
}

pub struct Task {
    /// Línea (desde 0) en el texto completo de la nota.
    pub line: usize,
    pub done: bool,
    pub text: String,
}

/// Tareas `- [ ]` / `- [x]` de una nota (espejo de src/shared/tasks.ts); ignora el código,
/// los `%%comentarios%%` y las propiedades.
pub fn extract_tasks(text: &str) -> Vec<Task> {
    static TASK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^((?:[ \t]*>)*[ \t]*(?:[-*+]|[0-9]{1,9}[.)])[ \t]+\[)([ xX])\][ \t]+(\S.*)$").unwrap()
    });
    static COMMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"%%[\s\S]*?%%").unwrap());
    // Espacios de la misma cantidad de bytes: las posiciones no se corren.
    let blank = |s: &str| s.bytes().map(|b| if b == b'\n' { '\n' } else { ' ' }).collect::<String>();
    let start = split_frontmatter(text).map_or(0, |f| f.1);
    let code = mask_code(text);
    let body = COMMENT.replace_all(&code[start..], |c: &regex::Captures| blank(&c[0]));
    let masked = blank(&text[..start]) + &body;
    let lines = text.split('\n').zip(masked.split('\n')).enumerate();
    lines
        .filter_map(|(line, (raw, masked))| {
            let c = TASK.captures(raw.trim_end_matches('\r'))?;
            // La casilla tiene que seguir visible tras enmascarar: si no, es código o un comentario.
            let visible = masked.as_bytes().get(c[1].len() - 1) == Some(&b'[');
            visible.then(|| Task { line, done: &c[2] != " ", text: c[3].trim().into() })
        })
        .collect()
}

pub struct TagHit {
    pub tag: String,
    /// `None` si viene de las propiedades.
    pub line: Option<usize>,
}

pub fn extract_tags(text: &str) -> Vec<TagHit> {
    let mut out = vec![];
    for (key, value) in read_properties(text) {
        let list = match value {
            Prop::List(l) if key == "tags" || key == "tag" => l,
            Prop::Text(t) if key == "tags" || key == "tag" => {
                t.split(|c: char| c == ',' || c.is_whitespace()).map(String::from).collect()
            }
            _ => continue,
        };
        for t in list {
            let tag = t.strip_prefix('#').unwrap_or(&t).trim();
            if !tag.is_empty() {
                out.push(TagHit { tag: tag.into(), line: None });
            }
        }
    }
    let body = split_frontmatter(text).map_or(0, |f| f.1);
    let mut offset = 0;
    for (ln, line) in mask_code(text).split('\n').enumerate() {
        if offset + line.len() >= body {
            let hits = find_tags(line).into_iter().filter(|(_, at)| offset + at >= body);
            out.extend(hits.map(|(tag, _)| TagHit { tag, line: Some(ln) }));
        }
        offset += line.len() + 1;
    }
    out
}

/// `#a` incluye a `#a/b`, sin distinguir mayúsculas.
pub fn tag_matches(tag: &str, query: &str) -> bool {
    let (t, q) = (tag.to_lowercase(), query.to_lowercase());
    let q = q.strip_prefix('#').unwrap_or(&q);
    t.strip_prefix(q).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_and_properties() {
        let text = "---\ntags: [uno, \"#dos\"]\nfecha: 2026-01-02\nn: 3\n---\n#tres/x y (#cuatro) `#no` #2024 color: #fff #1e1e1e [[a#b]]\n```\n#no\n```\n<b style=\"#f00\"> #cafe";
        let tags: Vec<_> = extract_tags(text).into_iter().map(|t| (t.tag, t.line)).collect();
        let want = [("uno", None), ("dos", None), ("tres/x", Some(5)), ("cuatro", Some(5)), ("cafe", Some(9))];
        assert_eq!(tags, want.map(|(t, l)| (t.to_string(), l)));
        assert_eq!(read_properties(text)[1].1, Prop::Text("2026-01-02".into()));
        assert!(tag_matches("Tres/x", "#tres") && !tag_matches("tresx", "#tres"));
        assert!(read_properties("---\na: [\n---\n").is_empty());
    }
}
