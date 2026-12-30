//! Plugins externos: una carpeta por plugin con su `plugin.json`. Acá solo se descubren y
//! se leen; el código corre aislado en un iframe (ver protocols.rs).

use crate::i18n::{t, tf};
use crate::fsx::atomic_write;
use crate::settings;
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::cmp::Ordering;
use std::path::{Component, Path, PathBuf};

/// Igual que `HOST_API_VERSION` en src/shared/ipc.ts.
const API: u64 = 3;
/// La que miran los plugins en `minAppVersion`.
const GEODE: &str = env!("CARGO_PKG_VERSION");

/// Los que se ofrecen en Ajustes: (plugin.json, main.js). Van dentro de la app.
const CATALOG: [(&str, &str); 4] = [
    (include_str!("../../examples/plugins/calendario/plugin.json"), include_str!("../../examples/plugins/calendario/main.js")),
    (include_str!("../../examples/plugins/meta-diaria/plugin.json"), include_str!("../../examples/plugins/meta-diaria/main.js")),
    (include_str!("../../examples/plugins/citas/plugin.json"), include_str!("../../examples/plugins/citas/main.js")),
    (include_str!("../../examples/plugins/barras-de-progreso/plugin.json"), include_str!("../../examples/plugins/barras-de-progreso/main.js")),
];

pub fn dir() -> PathBuf {
    settings::dir().join("plugins")
}
pub fn enabled() -> Value {
    let map = settings::load()["plugins"]["enabled"].take();
    if map.is_object() { map } else { json!({}) }
}
pub fn set_enabled(id: &str, on: bool) -> Result<()> {
    settings::update(|s| s["plugins"]["enabled"][id] = on.into())
}

fn compare(a: &str, b: &str) -> Ordering {
    let part = |v: &str, i: usize| v.split('.').nth(i).map_or(0, |p| {
        p.chars().take_while(char::is_ascii_digit).collect::<String>().parse::<u64>().unwrap_or(0)
    });
    (0..a.split('.').count().max(b.split('.').count())).map(|i| part(a, i).cmp(&part(b, i))).find(|o| o.is_ne()).unwrap_or(Ordering::Equal)
}

/// Por qué no anda con esta versión. El manifiesto es de un tercero: se valida cada tipo.
fn incompatible(m: &Value) -> Option<String> {
    if let Some(api) = m.get("apiVersion") {
        match api.as_u64() {
            None | Some(0) => return Some(tf("apiVersion inválido: se espera un entero ≥ 1 (recibido {value})", &[("value", &api.to_string())])),
            Some(n) if n > API => {
                return Some(tf("Requiere API de plugins v{required}; esta versión de Geode soporta v{supported}", &[("required", &n.to_string()), ("supported", &API.to_string())]));
            }
            _ => {}
        }
    }
    let min = m.get("minAppVersion")?;
    let Some(min) = min.as_str() else {
        return Some(tf("minAppVersion inválido: se espera una cadena \"x.y.z\" (recibido {value})", &[("value", &min.to_string())]));
    };
    compare(min, GEODE).is_gt().then(|| tf("Requiere Geode ≥ {required} (versión actual {current})", &[("required", min), ("current", GEODE)]))
}

/// Los que están rotos se listan con su error, para verlos en Ajustes.
fn scan(dir: &Path, enabled: &Value) -> Result<Vec<Value>> {
    std::fs::create_dir_all(dir)?;
    let mut out = vec![];
    for entry in std::fs::read_dir(dir)?.flatten() {
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let (path, name) = (entry.path(), entry.file_name().to_string_lossy().into_owned());
        let mut base = json!({"id": name, "name": name, "version": "0.0.0", "main": "main.js"});
        let read = std::fs::read(path.join("plugin.json")).map_err(anyhow::Error::from).and_then(|raw| Ok(serde_json::from_slice::<Value>(&raw)?));
        let (manifest, on, error) = match read {
            Err(e) => (base, false, Some(tf("No se pudo leer plugin.json: {error}", &[("error", &e.to_string())]))),
            Ok(m) if ["id", "name", "main"].iter().any(|k| m[*k].as_str().is_none_or(str::is_empty)) => {
                for (k, v) in m.as_object().into_iter().flatten().filter(|(_, v)| !v.is_null()) {
                    base[k] = v.clone();
                }
                (base, false, Some(t("Manifiesto incompleto: faltan id, name o main")))
            }
            Ok(m) => {
                let on = enabled[m["id"].as_str().unwrap_or_default()] == true;
                let error = incompatible(&m);
                (m, on, error)
            }
        };
        let mut plugin = json!({"manifest": manifest, "dir": path, "enabled": on});
        if let Some(e) = error {
            plugin["error"] = e.into();
        }
        out.push(plugin);
    }
    Ok(out)
}
pub fn list() -> Result<Vec<Value>> {
    scan(&dir(), &enabled())
}

/// `plugin.json` y `main.js` de uno del catálogo.
fn offered(id: &str) -> Result<(&'static str, &'static str)> {
    CATALOG
        .into_iter()
        .find(|(m, _)| serde_json::from_str::<Value>(m).is_ok_and(|m| m["id"] == id))
        .ok_or_else(|| anyhow!(tf("Plugin no encontrado: {id}", &[("id", id)])))
}
pub fn catalog() -> Result<Vec<Value>> {
    let installed = scan(&dir(), &json!({}))?;
    CATALOG
        .iter()
        .map(|(m, _)| {
            let m: Value = serde_json::from_str(m)?;
            let mine = installed.iter().find(|p| p["manifest"]["id"] == m["id"]);
            let version = |m: &Value| m["version"].as_str().unwrap_or_default().to_owned();
            let update = mine.is_some_and(|p| compare(&version(&p["manifest"]), &version(&m)).is_lt());
            Ok(json!({"manifest": m, "update": update}))
        })
        .collect()
}
/// La carpeta donde está instalado, o la que le toca. Nunca una ocupada por otro plugin.
fn home(dir: &Path, id: &str) -> Result<PathBuf> {
    let all = scan(dir, &json!({}))?;
    if let Some(p) = all.iter().find(|p| p["manifest"]["id"] == id) {
        return Ok(p["dir"].as_str().unwrap_or_default().into());
    }
    let free = dir.join(id);
    if free.exists() {
        bail!(tf("Ya hay otra carpeta con el nombre «{name}» en tus plugins", &[("name", id)]));
    }
    Ok(free)
}
pub fn install(dir: &Path, id: &str) -> Result<()> {
    let (manifest, main) = offered(id)?;
    let home = home(dir, id)?;
    atomic_write(&home.join("main.js"), main)?;
    atomic_write(&home.join("plugin.json"), manifest)
}
/// Borra sólo lo que instaló Geode; si la carpeta tenía algo más, queda.
pub fn uninstall(dir: &Path, id: &str) -> Result<()> {
    offered(id)?;
    let home = home(dir, id)?;
    for name in ["plugin.json", "main.js"] {
        if home.join(name).exists() {
            std::fs::remove_file(home.join(name))?;
        }
    }
    let _ = std::fs::remove_dir(home);
    Ok(())
}

fn source(dir: &Path, id: &str) -> Result<String> {
    let all = scan(dir, &json!({}))?;
    let p = all.iter().find(|p| p["manifest"]["id"] == id).ok_or_else(|| anyhow!(tf("Plugin no encontrado: {id}", &[("id", id)])))?;
    let main = p["manifest"]["main"].as_str().unwrap_or_default().replace('\\', "/");
    if Path::new(&main).components().any(|c| !matches!(c, Component::Normal(_) | Component::CurDir)) {
        bail!(t("El campo \"main\" del manifiesto no puede ser absoluto ni salir de la carpeta"));
    }
    Ok(std::fs::read_to_string(Path::new(p["dir"].as_str().unwrap_or_default()).join(main))?)
}
pub fn read_source(id: &str) -> Result<String> {
    source(&dir(), id)
}

#[cfg(test)]
#[test]
fn plugins_are_checked() {
    let dir = tempfile::tempdir().unwrap();
    let add = |name: &str, manifest: &str| {
        std::fs::create_dir(dir.path().join(name)).unwrap();
        std::fs::write(dir.path().join(name).join("plugin.json"), manifest).unwrap();
        std::fs::write(dir.path().join(name).join("main.js"), "hola").unwrap();
    };
    add("a", r#"{"id":"a","name":"A","main":"main.js","minAppVersion":"0.1.0"}"#);
    for (m, _) in CATALOG {
        let m: Value = serde_json::from_str(m).unwrap();
        let id = m["id"].as_str().unwrap();
        assert_eq!(incompatible(&m), None);
        install(dir.path(), id).unwrap();
        install(dir.path(), id).unwrap(); // actualizar pisa sólo lo propio
        assert!(source(dir.path(), id).unwrap().contains(id));
        uninstall(dir.path(), id).unwrap();
        assert!(!dir.path().join(id).exists());
    }
    std::fs::create_dir(dir.path().join("citas")).unwrap();
    std::fs::write(dir.path().join("citas/mio.txt"), "x").unwrap();
    add("b", r#"{"id":"b","name":"B","main":"../a/main.js","apiVersion":"2"}"#);
    add("c", r#"{"id":"c","name":"C","main":"main.js","minAppVersion":"99.0"}"#);
    add("d", "{");
    let all = scan(dir.path(), &json!({"a": true})).unwrap();
    let get = |id: &str| all.iter().find(|p| p["manifest"]["id"] == id).unwrap();
    assert!(get("a")["enabled"] == true && get("a").get("error").is_none());
    assert!(["b", "c", "d"].iter().all(|id| get(id)["error"].is_string()));
    assert_eq!(source(dir.path(), "a").unwrap(), "hola");
    assert!(source(dir.path(), "b").is_err());
}
