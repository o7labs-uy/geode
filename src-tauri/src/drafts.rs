//! Borradores: otra versión de una nota, para probar sin tocarla. Van con la carpeta
//! (`.geode/borradores.json`) pero fuera del historial hasta que se pasan a la nota.

use crate::fsx::atomic_write;
use crate::git;
use crate::i18n::{t, tf};
use crate::links::display_name;
use crate::vault::Vault;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Mutex;

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Draft {
    /// La nota como estaba al empezar el borrador.
    pub base: String,
    pub text: String,
}
type Drafts = BTreeMap<String, Draft>;

// ponytail: un archivo con todos los borradores; uno por nota si alguna vez son cientos.
static LOCK: Mutex<()> = Mutex::new(());

fn load(v: &Vault) -> Result<Drafts> {
    match std::fs::read(v.root.join(".geode").join("borradores.json")) {
        // Ilegible no es vacío: tomarlo por vacío lo pisaría en el próximo guardado.
        Ok(raw) => serde_json::from_slice(&raw).with_context(|| t("No se pudieron leer los borradores")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Drafts::new()),
        Err(e) => Err(e.into()),
    }
}
fn change<T>(v: &Vault, f: impl FnOnce(&mut Drafts) -> T) -> Result<T> {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = load(v)?;
    let before = all.clone();
    let out = f(&mut all);
    if all != before {
        atomic_write(&v.root.join(".geode").join("borradores.json"), serde_json::to_string_pretty(&all)?)?;
    }
    Ok(out)
}
fn under(path: &str, dir: &str) -> bool {
    path == dir || path.strip_prefix(dir).is_some_and(|r| r.starts_with('/'))
}

pub fn get(v: &Vault, path: &str) -> Result<Option<Draft>> {
    Ok(load(v)?.remove(path))
}
/// `None` lo quita (ya se pasó a la nota, o no llegó a tener cambios).
pub fn set(v: &Vault, path: &str, draft: Option<Draft>) -> Result<()> {
    v.abs(path)?;
    change(v, |all| match draft {
        Some(d) => drop(all.insert(path.into(), d)),
        None => drop(all.remove(path)),
    })
}
/// La nota (o su carpeta) cambió de lugar.
pub fn follow_move(v: &Vault, from: &str, to: &str) -> Result<()> {
    change(v, |all| {
        for path in all.keys().filter(|p| under(p, from)).cloned().collect::<Vec<_>>() {
            if let Some(d) = all.remove(&path) {
                all.insert(format!("{to}{}", &path[from.len()..]), d);
            }
        }
    })
}
/// Descarta los borradores de una nota o carpeta. Antes quedan en el historial de la
/// nota, así que se recuperan volviendo atrás. Devuelve si guardó algo.
pub fn discard(v: &Vault, path: &str) -> Result<bool> {
    let mut saved = false;
    for (p, d) in load(v)?.into_iter().filter(|(p, _)| under(p, path)) {
        if d.text != d.base {
            let message = tf("Borrador descartado de «{name}»", &[("name", display_name(&p))]);
            saved |= git::park(&v.root, &p, &d.text, &message)?;
        }
        change(v, |all| all.remove(&p))?;
    }
    Ok(saved)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_borrador_sigue_a_la_nota_y_descartado_queda_en_el_historial() {
        let dir = tempfile::tempdir().unwrap();
        let v = Vault::open(dir.path()).unwrap();
        git::ensure_repo(&v.root).unwrap();
        v.write_note("a/uno.md", "nota\n").unwrap();
        v.write_note("otra.md", "sin guardar\n").unwrap();
        git::commit_paths(&v.root, &["a/uno.md".into()], "uno", None).unwrap();
        let d = Draft { base: "nota\n".into(), text: "nota probada\n".into() };
        set(&v, "a/uno.md", Some(d.clone())).unwrap();
        assert!(set(&v, "../fuera.md", Some(d.clone())).is_err());
        v.rename("a", "b").unwrap();
        follow_move(&v, "a", "b").unwrap();
        assert_eq!(get(&v, "b/uno.md").unwrap(), Some(d));

        assert!(discard(&v, "b/uno.md").unwrap());
        assert_eq!(get(&v, "b/uno.md").unwrap(), None);
        assert_eq!(v.read_note("b/uno.md").unwrap(), "nota\n");
        let texts: Vec<_> = git::note_versions(&v.root, "b/uno.md").unwrap().iter().map(|x| x["text"].as_str().unwrap().to_string()).collect();
        assert_eq!(texts.last().unwrap(), "nota\n");
        assert!(texts.contains(&"nota probada\n".to_string()));
        assert!(git::changes(&v.root).unwrap().contains(&"otra.md".to_string()), "lo pendiente no se toca");

        std::fs::write(v.root.join(".geode/borradores.json"), "{roto").unwrap();
        assert!(set(&v, "otra.md", None).is_err());
        assert_eq!(std::fs::read_to_string(v.root.join(".geode/borradores.json")).unwrap(), "{roto");
    }
}
