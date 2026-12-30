//! Ajustes de la app (no del cuaderno): `settings.json` en la carpeta de datos, con la
//! misma forma que en la versión Electron. Las claves NO van acá: viven en el almacén de
//! credenciales del sistema.

use crate::fsx::atomic_write;
use anyhow::Result;
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

static DIR: OnceLock<PathBuf> = OnceLock::new();
static LOCK: Mutex<()> = Mutex::new(());

pub fn init(dir: PathBuf) {
    let _ = DIR.set(dir);
}
/// Carpeta de datos de la app.
pub fn dir() -> &'static Path {
    // Las pruebas corren en cualquier orden: la primera que la pide crea una temporal para todas.
    #[cfg(test)]
    DIR.get_or_init(|| tempfile::tempdir().unwrap().keep());
    DIR.get().expect("settings::init")
}

pub fn load() -> Value {
    let raw = std::fs::read(dir().join("settings.json")).unwrap_or_default();
    serde_json::from_slice(&raw).ok().filter(Value::is_object).unwrap_or_else(|| json!({}))
}
/// Lee, cambia y guarda, de a uno: dos cambios a la vez no se pisan.
pub fn update<T>(change: impl FnOnce(&mut Value) -> T) -> Result<T> {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = load();
    let out = change(&mut s);
    atomic_write(&dir().join("settings.json"), serde_json::to_vec_pretty(&s)?)?;
    Ok(out)
}
/// Cambia un valor de una sección (`s[section][key]`); `null` lo quita.
pub fn set(section: &str, key: &str, value: Value) -> Result<()> {
    update(|s| {
        if !s[section].is_object() {
            s[section] = json!({});
        }
        let section = s[section].as_object_mut().unwrap();
        if value.is_null() { section.shift_remove(key) } else { section.insert(key.into(), value) };
    })
}

/// La primera vez, trae los ajustes, los cuadernos conocidos y los plugins de la versión Electron.
/// Las claves no: estaban cifradas para esa app. La carpeta vieja no se toca.
pub fn import_electron(old: &Path) -> Result<()> {
    import(old, dir())
}
fn import(old: &Path, new: &Path) -> Result<()> {
    let file = new.join("settings.json");
    if file.exists() {
        return Ok(());
    }
    let Ok(raw) = std::fs::read(old.join("settings.json")) else { return Ok(()) };
    let mut s: Value = serde_json::from_slice(&raw)?;
    for (section, keys) in [("ai", ["key", "keyEncrypted", ""]), ("github", ["token", "tokenEncrypted", "login"])] {
        if let Some(section) = s.get_mut(section).and_then(Value::as_object_mut) {
            section.retain(|k, _| !keys.contains(&k.as_str()));
        }
    }
    copy_dir(&old.join("plugins"), &new.join("plugins"))?;
    atomic_write(&file, serde_json::to_vec_pretty(&s)?) // último: si algo falló, se reintenta
}
fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    let Ok(entries) = std::fs::read_dir(from) else { return Ok(()) };
    std::fs::create_dir_all(to)?;
    for e in entries.flatten() {
        let (kind, to) = (e.file_type()?, to.join(e.file_name()));
        if kind.is_dir() {
            copy_dir(&e.path(), &to)?;
        } else if kind.is_file() {
            std::fs::copy(e.path(), to)?;
        }
    }
    Ok(())
}

// ── Cuadernos conocidos ───────────────────────────────────────────────────────

pub fn known_vaults() -> Vec<String> {
    strings(&load()["knownVaults"])
}
pub fn strings(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(Into::into)).collect()
}
/// Lo deja como último abierto y primero de la lista.
pub fn remember_vault(root: &str) -> Result<()> {
    update(|s| {
        let mut known = strings(&s["knownVaults"]);
        known.retain(|v| v != root);
        known.insert(0, root.into());
        s["lastVault"] = root.into();
        s["knownVaults"] = known.into();
    })
}
/// Lo saca de la lista. Devuelve cuál queda como último.
pub fn forget_vault(root: &str) -> Result<Option<String>> {
    update(|s| {
        let mut known = strings(&s["knownVaults"]);
        known.retain(|v| v != root);
        if s["lastVault"] == root {
            s["lastVault"] = known.first().cloned().into();
        }
        s["knownVaults"] = known.into();
        s["lastVault"].as_str().map(Into::into)
    })
}

/// Último commit subido por rama, de ESE cuaderno: nunca se mezclan entre cuadernos.
pub fn pushed(root: &str) -> Map<String, Value> {
    load()["github"]["pushedByVault"][root].as_object().cloned().unwrap_or_default()
}
pub fn set_pushed(root: &str, branch: &str, oid: &str) -> Result<()> {
    update(|s| s["github"]["pushedByVault"][root][branch] = oid.into())
}

// ── Claves ──────────────────────────────────────────────────────────────────

#[derive(Clone, Copy)]
pub enum Secret {
    OpenRouter,
    Github,
}
fn entry(which: Secret) -> keyring::Result<keyring::Entry> {
    keyring::Entry::new("geode-rs", match which {
        Secret::OpenRouter => "openrouter-api-key",
        Secret::Github => "github-token",
    })
}
pub fn secret(which: Secret) -> Option<String> {
    entry(which).and_then(|e| e.get_password()).ok().filter(|k| !k.is_empty())
}
/// Vacía = borrarla.
pub fn set_secret(which: Secret, value: &str) -> Result<()> {
    let e = entry(which)?;
    match value.trim() {
        "" => match e.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.into()),
        },
        v => Ok(e.set_password(v)?),
    }
}

#[test]
fn trae_lo_de_electron_una_sola_vez_y_sin_claves() {
    let (old, new) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    import(old.path(), new.path()).unwrap(); // sin versión anterior no pasa nada
    assert!(!new.path().join("settings.json").exists());

    std::fs::create_dir_all(old.path().join("plugins/uno")).unwrap();
    std::fs::write(old.path().join("plugins/uno/main.js"), "1").unwrap();
    let was = json!({"lastVault": "a", "ai": {"key": "x", "model": "m"}, "github": {"token": "x", "login": "l", "autoPush": true}});
    std::fs::write(old.path().join("settings.json"), was.to_string()).unwrap();
    import(old.path(), new.path()).unwrap();
    let read = || serde_json::from_slice::<Value>(&std::fs::read(new.path().join("settings.json")).unwrap()).unwrap();
    assert_eq!(read(), json!({"lastVault": "a", "ai": {"model": "m"}, "github": {"autoPush": true}}));
    assert!(new.path().join("plugins/uno/main.js").exists());

    std::fs::write(new.path().join("settings.json"), "{}").unwrap();
    import(old.path(), new.path()).unwrap();
    assert_eq!(read(), json!({}));
}
