//! Traducciones: el texto en español es la clave (ver src/shared/i18n). El diccionario
//! inglés es el mismo de la interfaz, exportado por scripts/i18n-json.mjs.

use std::collections::HashMap;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static EN: LazyLock<HashMap<String, String>> =
    LazyLock::new(|| serde_json::from_str(include_str!("../gen/en.json")).expect("en.json"));
static ENGLISH: AtomicBool = AtomicBool::new(false);

pub fn is_en() -> bool {
    ENGLISH.load(Relaxed)
}
pub fn locale() -> &'static str {
    if is_en() { "en" } else { "es" }
}

/// `pref`: "es", "en" o "system". Cualquier idioma del sistema que no sea español cae en inglés.
pub fn set_pref(pref: &str) {
    let en = match pref {
        "es" => false,
        "en" => true,
        _ => !system_locale().to_lowercase().starts_with("es"),
    };
    ENGLISH.store(en, Relaxed);
}

#[cfg(windows)]
fn system_locale() -> String {
    let mut buf = [0u16; 85];
    let n = unsafe { windows::Win32::Globalization::GetUserDefaultLocaleName(&mut buf) };
    String::from_utf16_lossy(&buf[..(n.max(1) - 1) as usize])
}
#[cfg(not(windows))]
fn system_locale() -> String {
    std::env::var("LC_ALL").or_else(|_| std::env::var("LANG")).unwrap_or_default()
}

pub fn t(text: &str) -> String {
    if is_en() { EN.get(text).cloned().unwrap_or_else(|| text.into()) } else { text.into() }
}

/// Como `t`, con `{variables}`.
pub fn tf(text: &str, params: &[(&str, &str)]) -> String {
    // Una sola pasada: el valor de una variable nunca se vuelve a interpolar.
    static VAR: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"\{(\w+)\}").unwrap());
    let text = t(text);
    let value = |c: &regex::Captures| {
        params.iter().find(|p| p.0 == &c[1]).map_or_else(|| c[0].to_string(), |p| p.1.to_string())
    };
    VAR.replace_all(&text, value).into_owned()
}
