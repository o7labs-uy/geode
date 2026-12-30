//! Corrector ortográfico: el de Windows, en español y en inglés a la vez. Una palabra está
//! mal solo si no la acepta ninguno de los dos.

use crate::i18n::locale;
use crate::settings;
use anyhow::Result;

/// Idiomas con los que se corrige. Vacío = no hay corrector para el idioma de la app: sin él,
/// marcaría todo lo que la persona escribe.
pub fn languages() -> Vec<String> {
    let found = system::languages();
    if found.iter().any(|l| l.starts_with(locale())) { found } else { vec![] }
}

fn personal() -> Vec<String> {
    settings::strings(&settings::load()["spell"]["words"])
}

/// De esas palabras, las que están mal escritas.
pub fn misspelled(words: Vec<String>) -> Result<Vec<String>> {
    let langs = languages();
    if langs.is_empty() {
        return Ok(vec![]);
    }
    let known = personal();
    let words = words.into_iter().filter(|w| w.len() <= 100 && !known.contains(&w.to_lowercase())).collect();
    check(&langs, words)
}

fn check(langs: &[String], words: Vec<String>) -> Result<Vec<String>> {
    let mut bad = system::misspelled(langs, words)?;
    if let Some(es) = langs.iter().find(|l| l.starts_with("es")) {
        let verbs = bad.iter().filter_map(|w| infinitive(w)).collect();
        let unknown = system::misspelled(std::slice::from_ref(es), verbs)?;
        bad.retain(|w| infinitive(w).is_none_or(|v| unknown.contains(&v)));
    }
    Ok(bad)
}

/// El infinitivo de una forma con «vos», que Windows no conoce en ninguna variante del español:
/// tenés → tener, probá → probar, fijate → fijar, decímelo → decir.
fn infinitive(word: &str) -> Option<String> {
    let word = word.to_lowercase();
    if word == "sos" {
        return Some("ser".into());
    }
    let strip = |w: &str| {
        let ends = ["nos", "los", "las", "les", "me", "te", "lo", "la", "le"];
        ends.iter().find_map(|e| w.strip_suffix(e)).map(String::from)
    };
    let plain = |w: &str| w.ends_with(['a', 'e', 'i']).then(|| format!("{w}r"));
    let accented = |w: &str| {
        let vowel = match w.chars().last()? { 'á' => 'a', 'é' => 'e', 'í' => 'i', _ => return None };
        Some(format!("{}{vowel}r", &w[..w.len() - 2]))
    };
    // Sin pronombre y con dos lleva tilde; con uno, no.
    accented(word.strip_suffix('s').unwrap_or(&word))
        .or_else(|| plain(&strip(&word)?))
        .or_else(|| accented(&strip(&strip(&word)?)?))
        .filter(|v| v.chars().count() > 2)
}

/// Hasta cinco propuestas, alternando idiomas.
pub fn suggest(word: &str) -> Result<Vec<String>> {
    let lists = system::suggest(&languages(), word)?;
    let mut out: Vec<String> = vec![];
    for i in 0..5 {
        for s in lists.iter().filter_map(|l| l.get(i)) {
            if !out.contains(s) {
                out.push(s.clone());
            }
        }
    }
    out.truncate(5);
    Ok(out)
}

/// La suma al diccionario de Geode (no toca el de Windows).
pub fn add(word: &str) -> Result<()> {
    let mut words = personal();
    let word = word.trim().to_lowercase();
    if word.is_empty() || words.contains(&word) {
        return Ok(());
    }
    words.push(word);
    settings::set("spell", "words", words.into())
}

#[cfg(windows)]
mod system {
    use anyhow::Result;
    use windows::Win32::Globalization::{ISpellChecker, ISpellCheckerFactory, SpellCheckerFactory};
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, IEnumString,
    };
    use windows::core::{HSTRING, PWSTR};

    fn factory() -> Result<ISpellCheckerFactory> {
        // SAFETY: cada hilo inicia COM antes de usarlo; repetirlo es inofensivo.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            Ok(CoCreateInstance(&SpellCheckerFactory, None, CLSCTX_INPROC_SERVER)?)
        }
    }

    fn collect(list: &IEnumString) -> Vec<String> {
        let mut out = vec![];
        loop {
            let mut item = [PWSTR::null()];
            // SAFETY: `Next` deja en `item` un texto que hay que liberar acá.
            unsafe {
                let _ = list.Next(&mut item, None);
                if item[0].is_null() {
                    return out;
                }
                out.push(item[0].to_string().unwrap_or_default());
                CoTaskMemFree(Some(item[0].0 as _));
            }
        }
    }

    pub fn languages() -> Vec<String> {
        let all = factory().and_then(|f| Ok(collect(&unsafe { f.SupportedLanguages()? }))).unwrap_or_default();
        let pick = |options: &[&str], prefix: &str| {
            let exact = options.iter().find(|o| all.iter().any(|l| l == *o)).map(|o| o.to_string());
            exact.or_else(|| all.iter().find(|l| l.starts_with(prefix)).cloned())
        };
        [pick(&["es-UY", "es-AR"], "es"), pick(&["en-US"], "en")].into_iter().flatten().collect()
    }

    fn checkers(langs: &[String]) -> Result<Vec<ISpellChecker>> {
        let f = factory()?;
        langs.iter().map(|l| Ok(unsafe { f.CreateSpellChecker(&HSTRING::from(l))? })).collect()
    }

    pub fn misspelled(langs: &[String], words: Vec<String>) -> Result<Vec<String>> {
        let checkers = checkers(langs)?;
        // Ante un error del corrector, la palabra se da por buena.
        let wrong = |c: &ISpellChecker, w: &HSTRING| unsafe {
            let mut error = None;
            c.Check(w).is_ok_and(|e| e.Next(&mut error).is_ok()) && error.is_some()
        };
        Ok(words.into_iter().filter(|w| { let w = HSTRING::from(w); checkers.iter().all(|c| wrong(c, &w)) }).collect())
    }

    pub fn suggest(langs: &[String], word: &str) -> Result<Vec<Vec<String>>> {
        let word = HSTRING::from(word);
        checkers(langs)?.iter().map(|c| Ok(collect(&unsafe { c.Suggest(&word)? }))).collect()
    }
}

// ponytail: solo Windows; en macOS iría NSSpellChecker cuando se pruebe ahí.
#[cfg(not(windows))]
mod system {
    use anyhow::Result;
    pub fn languages() -> Vec<String> {
        vec![]
    }
    pub fn misspelled(_: &[String], _: Vec<String>) -> Result<Vec<String>> {
        Ok(vec![])
    }
    pub fn suggest(_: &[String], _: &str) -> Result<Vec<Vec<String>>> {
        Ok(vec![])
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::{check, system};

    #[test]
    fn a_word_is_wrong_only_if_no_language_knows_it() {
        let langs = system::languages();
        if langs.len() < 2 {
            return; // este Windows no tiene los dos idiomas
        }
        let bad = |words: &[&str]| check(&langs, words.iter().map(|w| w.to_string()).collect()).unwrap();
        assert_eq!(bad(&["canción", "software", "cancoin", "Montevideo", "herror", "website"]), ["cancoin", "herror"]);
        let vos = ["Tenés", "probá", "podés", "vení", "sos", "fijate", "decime", "guardalo", "decímelo", "vivís"];
        assert!(bad(&vos).is_empty(), "{:?}", bad(&vos));
        assert_eq!(bad(&["tenes", "probalmente", "cancelá", "xurpés"]), ["tenes", "probalmente", "xurpés"]);
        assert!(system::suggest(&langs, "herror").unwrap()[0].contains(&"error".to_string()));
    }
}
