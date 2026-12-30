//! Búsqueda sin tildes ni mayúsculas, con filtros (espejo de src/shared/search.ts y
//! query.ts). Lo que va a la interfaz se cuenta en unidades UTF-16, como JavaScript.

use crate::obsidian::{Prop, extract_tags, read_properties, tag_matches};
use regex::Regex;
use serde::Serialize;
use std::cmp::Ordering;
use std::sync::LazyLock;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

fn fold_char(c: char) -> impl Iterator<Item = char> {
    [c].into_iter().nfd().filter(|c| !is_combining_mark(*c)).flat_map(char::to_lowercase).collect::<Vec<_>>().into_iter()
}
pub fn fold(text: &str) -> String {
    if text.is_ascii() { text.to_ascii_lowercase() } else { text.chars().flat_map(fold_char).collect() }
}
pub fn fold_query(query: &str) -> String {
    fold(query.trim())
}

/// Orden alfabético para mostrar: sin tildes ni mayúsculas; signos, números, letras.
pub fn collate(a: &str, b: &str) -> Ordering {
    let class = |c: char| (if c.is_alphabetic() { 2 } else { c.is_numeric() as u8 }, c);
    let key = |s: &str| fold(s).chars().map(class).collect::<Vec<_>>();
    // Empate: minúscula antes que mayúscula.
    key(a).cmp(&key(b)).then_with(|| b.cmp(a))
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Match {
    pub line: usize,
    pub col: usize,
    pub length: usize,
    pub before: String,
    pub text: String,
    pub after: String,
}

pub fn utf16(s: &str) -> usize {
    s.encode_utf16().count()
}
pub fn head(s: &str, n: usize) -> &str {
    s.char_indices().nth(n).map_or(s, |(i, _)| &s[..i])
}
pub fn tail(s: &str, n: usize) -> &str {
    s.char_indices().rev().nth(n.saturating_sub(1)).map_or(s, |(i, _)| &s[i..])
}

/// Coincidencias de `query` (ya plegada), renglón por renglón.
pub fn search_text(content: &str, query: &str, limit: usize) -> Vec<Match> {
    const CONTEXT: usize = 40;
    let mut out = vec![];
    if query.is_empty() {
        return out;
    }
    for (ln, line) in content.split('\n').enumerate() {
        if !fold(line).contains(query) {
            continue;
        }
        // Texto plegado, y de qué carácter original (rango de bytes) salió cada byte.
        let (mut folded, mut map) = (String::new(), vec![]);
        for (i, c) in line.char_indices() {
            folded.extend(fold_char(c));
            map.resize(folded.len(), (i, i + c.len_utf8()));
        }
        for (i, _) in folded.match_indices(query) {
            if out.len() >= limit {
                return out;
            }
            let (start, end) = (map[i].0, map[i + query.len() - 1].1);
            let (before, after) = (tail(&line[..start], CONTEXT), head(&line[end..], CONTEXT * 2));
            let cut = |short: &str, full: usize| if short.len() < full { "…" } else { "" };
            out.push(Match {
                line: ln,
                col: utf16(&line[..start]),
                length: utf16(&line[start..end]),
                before: format!("{}{}", cut(before, start), before.trim_start()),
                text: line[start..end].into(),
                after: format!("{after}{}", cut(after, line.len() - end)),
            });
        }
    }
    out
}

// ── Filtros ─────────────────────────────────────────────────────────────────

#[derive(Debug, PartialEq)]
pub enum Filter {
    Tag { tag: String, negate: bool },
    /// `op`: ">", ">=", "<", "<=", "contains" o "exists".
    Prop { key: String, op: &'static str, value: String, negate: bool },
}

/// `estado:pendiente fecha:>2026-01-01 -#archivo texto libre` → texto y filtros.
pub fn parse_query(query: &str) -> (String, Vec<Filter>) {
    static TOKEN: LazyLock<fancy_regex::Regex> = LazyLock::new(|| {
        let re = r##"(-?)(?:#([^\s#"]+)|([\p{L}\p{N}_-]+):(?!//)(>=|<=|>|<)?("([^"]*)"?|[^\s"]*))|"([^"]*)"?|(\S+)"##;
        fancy_regex::Regex::new(re).unwrap()
    });
    let (mut words, mut filters) = (vec![], vec![]);
    for c in TOKEN.captures_iter(query).flatten() {
        let get = |i: usize| c.get(i).map(|m| m.as_str());
        let negate = get(1) == Some("-");
        if let Some(tag) = get(2) {
            filters.push(Filter::Tag { tag: tag.into(), negate });
        } else if let Some(key) = get(3) {
            let value = get(6).or(get(5)).unwrap_or_default();
            let op = match get(4) {
                Some(">=") => ">=",
                Some("<=") => "<=",
                Some(">") => ">",
                Some(_) => "<",
                None if value.is_empty() && get(6).is_none() => "exists",
                None => "contains",
            };
            filters.push(Filter::Prop { key: key.into(), op, value: value.into(), negate });
        } else if let Some(word) = get(7).or(get(8)) {
            words.push(word);
        }
    }
    (words.join(" ").trim().into(), filters)
}

fn compare(a: &str, b: &str) -> Ordering {
    let num = |s: &str| s.trim().parse::<f64>().ok().filter(|n| n.is_finite());
    match (num(a), num(b)) {
        (Some(x), Some(y)) => x.total_cmp(&y),
        _ => collate(a, b),
    }
}

/// true si la nota cumple todos los filtros.
pub fn matches_filters(text: &str, filters: &[Filter]) -> bool {
    if filters.is_empty() {
        return true;
    }
    let (props, tags) = (read_properties(text), extract_tags(text));
    filters.iter().all(|f| match f {
        Filter::Tag { tag, negate } => tags.iter().any(|t| tag_matches(&t.tag, tag)) != *negate,
        Filter::Prop { key, op, value, negate } => {
            let key = fold_query(key);
            let want = fold_query(value);
            let prop = props.iter().find(|p| fold_query(&p.0) == key);
            let hit = prop.is_some_and(|(_, prop)| {
                let values: Vec<String> = match prop {
                    Prop::Null => vec![],
                    Prop::Bool(true) => ["true", "si", "yes"].map(String::from).into(),
                    Prop::Bool(false) => ["false", "no"].map(String::from).into(),
                    Prop::Text(t) => vec![fold_query(t)],
                    Prop::List(l) => l.iter().map(|v| fold_query(v)).collect(),
                };
                match *op {
                    "exists" => true,
                    "contains" => want.is_empty() || values.iter().any(|v| v.contains(&want)),
                    op => values.iter().any(|v| match compare(v, &want) {
                        Ordering::Greater => op.starts_with('>'),
                        Ordering::Less => op.starts_with('<'),
                        Ordering::Equal => op.ends_with('='),
                    }),
                }
            });
            hit != *negate
        }
    })
}

/// Renglón donde se declara una propiedad.
pub fn property_line(text: &str, key: &str) -> Option<usize> {
    static KEY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"^["']?([^:"']+)["']?\s*:"#).unwrap());
    let mut lines = text.split('\n').map(str::trim_end).enumerate();
    if lines.next()?.1 != "---" {
        return None;
    }
    let key = fold_query(key);
    let inside = lines.take_while(|(_, l)| *l != "---" && *l != "...");
    inside.filter_map(|(i, l)| Some((i, fold_query(&KEY.captures(l)?[1])))).find(|(_, k)| *k == key).map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_without_accents_and_maps_back() {
        let m = &search_text("uno\n😀 la Canción ñ", &fold_query(" CANCION "), 20)[0];
        assert_eq!((m.line, m.col, m.length, m.text.as_str(), m.after.as_str()), (1, 6, 7, "Canción", " ñ"));
        assert_eq!(search_text("aaaa", "aa", 20).len(), 2);
        let long = format!("{}x{}", "a".repeat(60), "b".repeat(100));
        let m = &search_text(&long, "x", 1)[0];
        assert_eq!((utf16(&m.before), utf16(&m.after)), (41, 81));
    }

    #[test]
    fn filters() {
        let (text, f) = parse_query(r#"hola estado:"en curso" n:>=3 -#archivo https://x.y clave:"#);
        assert_eq!((text.as_str(), f.len()), ("hola https://x.y", 4));
        let note = "---\nestado: En Curso\nn: 10\nclave:\n---\n#trabajo";
        assert!(matches_filters(note, &f));
        for (q, ok) in [("n:<9", false), ("n:>9", true), ("-estado:curso", false), ("#trabajo", true), ("falta:", false)] {
            assert_eq!(matches_filters(note, &parse_query(q).1), ok, "{q}");
        }
        assert_eq!(property_line(note, "N"), Some(2));
    }

    #[test]
    fn alphabetical() {
        let mut v = vec!["Zeta", "árbol", "10", "_x", "banco", "Arbol", "2"];
        v.sort_by(|a, b| collate(a, b));
        assert_eq!(v, ["_x", "10", "2", "árbol", "Arbol", "banco", "Zeta"]);
    }
}
