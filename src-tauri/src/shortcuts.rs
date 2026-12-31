//! Atajos reasignables. La lista y las reglas son las de src/shared/shortcuts.ts, que es
//! quien los muestra y los compara; acá se validan antes de guardarlos.

use crate::i18n::{t, tf};
use crate::settings;
use anyhow::{Result, anyhow, bail};
use serde_json::{Map, Value, json};

/// Id, nombre, ámbito y atajo de fábrica.
pub const SHORTCUTS: [(&str, &str, &str, &str); 16] = [
    ("dictation", "Dictar (empezar / terminar)", "global", "CommandOrControl+Alt+Space"),
    ("saveVersion", "Guardar versión", "app", "CommandOrControl+S"),
    ("commandPalette", "Paleta de comandos", "app", "CommandOrControl+P"),
    ("quickOpen", "Abrir nota por nombre", "app", "CommandOrControl+O"),
    ("newNote", "Nueva nota", "app", "CommandOrControl+N"),
    ("newFolder", "Nueva carpeta", "app", "CommandOrControl+Shift+N"),
    ("search", "Buscar en todas las notas", "app", "CommandOrControl+Shift+F"),
    ("agent", "Preguntarle al agente", "app", "CommandOrControl+Shift+A"),
    ("dailyNote", "Abrir la nota de hoy", "app", "CommandOrControl+Shift+D"),
    ("splitRight", "Dividir editor a la derecha", "app", "CommandOrControl+\\"),
    ("toggleSidebar", "Mostrar u ocultar la barra lateral", "app", "CommandOrControl+Shift+B"),
    ("aiPrompt", "Pedirle a la IA", "editor", "CommandOrControl+K"),
    ("bold", "Negrita", "editor", "CommandOrControl+B"),
    ("italic", "Cursiva", "editor", "CommandOrControl+I"),
    ("strikethrough", "Tachado", "editor", "CommandOrControl+Shift+X"),
    ("inlineCode", "Código en línea", "editor", "CommandOrControl+E"),
];
const MODS: [&str; 5] = ["CommandOrControl", "Control", "Alt", "Shift", "Super"];
const KEYS: [&str; 15] = [
    "Space", "Tab", "Enter", "Backspace", "Delete", "Insert", "Home", "End", "PageUp", "PageDown", "Up", "Down", "Left", "Right", "Escape",
];

fn key(k: &str) -> Option<String> {
    let mut chars = k.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return Some(c.to_uppercase().collect());
    }
    let low = k.to_lowercase();
    match low.as_str() {
        "plus" => return Some("Plus".into()),
        "esc" => return Some("Escape".into()),
        "return" => return Some("Enter".into()),
        _ => {}
    }
    if low.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()).is_some_and(|n| (1..=24).contains(&n)) {
        return Some(low.to_uppercase());
    }
    KEYS.iter().find(|n| n.to_lowercase() == low).map(|n| n.to_string())
}

/// Modificadores sin repetir y en orden, y una sola tecla. `None` si no es válido.
pub fn normalize(raw: &str) -> Option<String> {
    let parts: Vec<&str> = raw.trim().split('+').map(str::trim).collect();
    let (mut mods, mut main) = (vec![], None);
    for (i, p) in parts.iter().enumerate() {
        let p = if p.is_empty() && i == parts.len() - 1 && i > 0 && parts[i - 1].is_empty() { "Plus" } else { p };
        if p.is_empty() {
            continue;
        }
        let modifier = match p.to_lowercase().as_str() {
            "commandorcontrol" | "cmdorctrl" | "mod" => "CommandOrControl",
            "control" | "ctrl" => "Control",
            "alt" | "option" | "altgr" => "Alt",
            "shift" => "Shift",
            "super" | "meta" | "command" | "cmd" => "Super",
            _ if main.is_some() => return None,
            _ => {
                main = Some(key(p)?);
                continue;
            }
        };
        mods.push(modifier);
    }
    let main = main?;
    Some(MODS.into_iter().filter(|m| mods.contains(m)).chain([main.as_str()]).collect::<Vec<_>>().join("+"))
}
/// Por qué no sirve para ese ámbito.
fn invalid(accel: &str, scope: &str) -> Option<String> {
    let (mods, key) = accel.rsplit_once('+').unwrap_or(("", accel));
    let strong = mods.split('+').any(|m| !m.is_empty() && m != "Shift");
    let is_fn = key.len() > 1 && key.starts_with('F') && key[1..].chars().all(|c| c.is_ascii_digit());
    if strong || (is_fn && scope != "global") {
        None
    } else if is_fn {
        Some(t("Un atajo global necesita Ctrl, Alt o Cmd para no robarle teclas a otras apps."))
    } else {
        Some(t("Usá al menos Ctrl, Alt o Cmd: una tecla sola chocaría con la escritura."))
    }
}

/// Los de fábrica, pisados por las reasignaciones que sean válidas.
fn resolve(overrides: &Value) -> Map<String, Value> {
    let own = |(id, _, scope, default): &(&str, &str, &str, &str)| {
        let set = overrides[*id].as_str().and_then(normalize).filter(|a| invalid(a, scope).is_none());
        (id.to_string(), Value::from(set.unwrap_or_else(|| default.to_string())))
    };
    SHORTCUTS.iter().map(own).collect()
}
pub fn current(id: &str) -> String {
    resolve(&settings::load()["shortcuts"])[id].as_str().unwrap_or_default().into()
}
pub fn state(global_registered: bool) -> Value {
    let bindings = resolve(&settings::load()["shortcuts"]);
    let customized: Vec<&str> = SHORTCUTS.iter().filter(|s| bindings[s.0] != s.3).map(|s| s.0).collect();
    json!({"bindings": bindings, "customized": customized, "globalRegistered": global_registered})
}

/// Valida un cambio contra los demás atajos. Devuelve el atajo final y si es global.
fn check(overrides: &Value, id: &str, accel: Option<&str>) -> Result<(String, bool)> {
    let def = SHORTCUTS.iter().find(|s| s.0 == id).ok_or_else(|| anyhow!(t("Atajo desconocido.")))?;
    let next = match accel {
        None => def.3.to_string(),
        Some(raw) => normalize(raw).ok_or_else(|| anyhow!(t("Esa combinación no se reconoce.")))?,
    };
    if let Some(why) = invalid(&next, def.2) {
        bail!(why);
    }
    let map = resolve(overrides);
    if let Some(clash) = SHORTCUTS.iter().find(|s| s.0 != id && map[s.0] == next.as_str()) {
        bail!(tf("Esa combinación ya la usa «{name}». Cambiá esa primero.", &[("name", &t(clash.1))]));
    }
    Ok((next, def.2 == "global"))
}
/// `register` prueba el global ANTES de guardar: si otra app lo tiene, queda el anterior.
pub fn set(id: &str, accel: Option<&str>, register: impl FnOnce(&str) -> bool) -> Result<()> {
    let (next, global) = check(&settings::load()["shortcuts"], id, accel)?;
    if global && !register(&next) {
        bail!(t("El sistema no dejó usar esa combinación (probablemente la usa otra app). Probá con otra."));
    }
    let default = SHORTCUTS.iter().any(|s| s.0 == id && s.3 == next);
    settings::set("shortcuts", id, if default { Value::Null } else { next.into() })
}

/// Como se lee en el teclado: "Ctrl+Alt+Espacio".
pub fn label(accel: &str) -> String {
    let mac = cfg!(target_os = "macos");
    let name = |p: &str| match p {
        "CommandOrControl" => if mac { "Cmd" } else { "Ctrl" }.into(),
        "Control" => "Ctrl".into(),
        "Alt" if mac => "Option".into(),
        "Super" if mac => "Cmd".into(),
        "Space" => t("Espacio"),
        "Plus" => "+".into(),
        "Escape" => "Esc".into(),
        "Up" => "↑".into(),
        "Down" => "↓".into(),
        "Left" => "←".into(),
        "Right" => "→".into(),
        p => p.to_string(),
    };
    accel.split('+').map(name).collect::<Vec<_>>().join("+")
}

#[cfg(test)]
#[test]
fn shortcuts_are_checked() {
    assert_eq!(normalize("shift+ctrl+f").unwrap(), "Control+Shift+F");
    assert_eq!(normalize("Mod++").unwrap(), "CommandOrControl+Plus");
    assert!(normalize("Ctrl+A+B").is_none() && normalize("Ctrl").is_none());
    let none = json!({});
    assert!(check(&none, "bold", Some("B")).is_err() && check(&none, "bold", Some("F6")).is_ok());
    assert!(check(&none, "dictation", Some("F6")).is_err());
    assert!(check(&none, "bold", Some("Mod+I")).is_err()); // la usa la cursiva
    assert!(check(&json!({"italic": "Mod+Shift+I"}), "bold", Some("Mod+I")).is_ok());
    assert_eq!(resolve(&json!({"bold": "basura+x+y"}))["bold"], "CommandOrControl+B");
}
