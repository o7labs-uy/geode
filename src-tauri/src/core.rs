//! El estado de la app y lo que pasa solo: versiones automáticas, respaldo, cambios de otros
//! programas y la bandeja. No depende de la ventana: `emit` no hace nada si no hay una.

use crate::ai::{Provider, Stop};
use crate::fsx::ms_of;
use crate::github::{DeviceCode, normalize_remote};
use crate::i18n::{is_en, t, tf};
use crate::inbox::{self, Action};
use crate::net::{Backup, Http, backup_error, classify_backup};
use crate::settings::{self, Secret};
use crate::vault::Vault;
use crate::{ai, fsx, git, github};
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

pub static APP: OnceLock<AppHandle> = OnceLock::new();

/// Aviso a la ventana de Geode. El canal es el de `IPC` en src/shared/ipc.ts.
pub fn emit(channel: &str, payload: impl serde::Serialize + Clone) {
    if let Some(app) = APP.get() {
        let _ = app.emit_to("main", channel, payload);
    }
}

#[derive(Default)]
pub struct State {
    /// El cuaderno abierto.
    vault: Mutex<Option<PathBuf>>,
    /// Ubicaciones que la persona eligió en el diálogo del sistema: la ventana solo puede
    /// pedir crear cuadernos ahí o en la de siempre.
    pub picked: Mutex<HashSet<PathBuf>>,
    pub device: Mutex<Option<DeviceCode>>,
    /// Pedido al agente en curso, de a uno, para poder detenerlo.
    pub agent: Mutex<Option<Stop>>,
    /// Cuadernos con una versión automática en curso.
    saving: Mutex<HashSet<PathBuf>>,
    next_snapshot: Mutex<Option<Instant>>,
    drafts: Mutex<HashMap<String, Arc<Mutex<Option<Value>>>>>,
    refresh_inbox: AtomicBool,
}
static STATE: LazyLock<State> = LazyLock::new(Default::default);
pub fn state() -> &'static State {
    &STATE
}
/// Un hilo que se cayó no deja trabada la app.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn key(root: &Path) -> String {
    root.display().to_string()
}
pub fn current() -> Option<PathBuf> {
    lock(&state().vault).clone()
}
pub fn close() {
    *lock(&state().vault) = None;
}
pub fn root() -> Result<PathBuf> {
    current().ok_or_else(|| anyhow!(t("No hay cuaderno abierto")))
}
pub fn vault() -> Result<Vault> {
    Vault::open(&root()?)
}
/// Lo deja abierto y como último usado.
pub fn open(root: &Path) -> Result<Value> {
    let v = Vault::open(root)?;
    git::ensure_repo(&v.root)?;
    settings::remember_vault(&key(&v.root))?;
    *lock(&state().vault) = Some(v.root.clone());
    restart_cadence();
    if let Some(app) = APP.get().filter(|a| a.try_state::<crate::eco::Eco>().is_some()) {
        crate::eco::changed(app); // la barra muestra a qué cuaderno van las cosas
    }
    Ok(v.info())
}
/// Solo cuadernos de la lista: nunca una ruta cualquiera que mande la ventana.
pub fn known(root: &str) -> Result<PathBuf> {
    if !settings::known_vaults().iter().any(|v| v == root) {
        bail!(t("Cuaderno desconocido"));
    }
    Ok(root.into())
}

// ── Versiones automáticas ─────────────────────────────────────────────────────────

/// Minutos entre versiones. Nunca configurado = 10; apagado o un valor raro = ninguna.
pub fn cadence(s: &Value) -> Option<u64> {
    match s["snapshots"].get("cadenceMinutes") {
        None => Some(10),
        Some(v) => v.as_u64().filter(|m| [5, 10, 15, 30].contains(m)),
    }
}
pub fn restart_cadence() {
    let next = cadence(&settings::load()).map(|m| Instant::now() + Duration::from_secs(m * 60));
    *lock(&state().next_snapshot) = next;
}

pub fn local_date() -> String {
    let now = chrono::Local::now();
    now.format(if is_en() { "%-m/%-d/%Y, %-I:%M:%S %p" } else { "%-d/%-m/%Y, %-H:%M:%S" }).to_string()
}

fn ai_title(root: &Path) -> Result<String> {
    let provider = Provider::current()?;
    let diff = git::pending_diff(root)?;
    if diff.is_empty() {
        bail!("nada para resumir");
    }
    let (title, body) = provider.version(&diff, &Stop::after(if provider.is_cli() { 60 } else { 10 }))?;
    let text = [title, body].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n\n");
    if text.is_empty() { Err(anyhow!("respuesta vacía")) } else { Ok(text) }
}

/// Versiona el cuaderno abierto si cambió. Nunca falla: también corre al salir.
/// `cadence`: solo ahí se le puede pedir un título a la IA, y si la persona lo activó.
/// Devuelve el cuaderno si se guardó algo, para respaldarlo.
pub fn snapshot(cadence: bool) -> Option<PathBuf> {
    let root = current()?;
    // De a una por cuaderno: la que está en curso ya captura lo de ahora.
    if !lock(&state().saving).insert(root.clone()) {
        return None;
    }
    let saved = std::panic::catch_unwind(|| {
        let ai = cadence && settings::load()["snapshots"]["aiTitles"] == true;
        let title = ai.then(|| ai_title(&root).inspect_err(|e| eprintln!("[snapshot] sin título de IA: {e}")).ok()).flatten();
        git::commit(&root, &title.unwrap_or_else(|| tf("Instantánea automática — {date}", &[("date", &local_date())])))
    });
    lock(&state().saving).remove(&root);
    match saved {
        Ok(Ok(oid)) => oid.map(|_| root),
        Ok(Err(e)) => {
            eprintln!("[snapshot] falló: {e}");
            None
        }
        Err(_) => None,
    }
}
/// La versión, y su respaldo sin esperar a la red.
pub fn snapshot_and_push(cadence: bool) {
    if let Some(root) = snapshot(cadence) {
        push_later(root);
    }
}

// ── Respaldo ─────────────────────────────────────────────────────────────────────

/// Sube las versiones a la nube, si el respaldo está activo. El destino es SIEMPRE el
/// remoto propio de ese cuaderno: es imposible que termine en el de otro. Nunca falla.
pub fn auto_push(root: &Path) {
    if settings::load()["github"]["autoPush"] != true {
        return;
    }
    let Some(remote) = git::get_remote(root) else { return };
    let Some(token) = settings::secret(Secret::Github) else { return };
    match git::sync(root, &normalize_remote(&remote), &token) {
        Ok(done) => {
            let _ = settings::set_pushed(&key(root), &done.branch, &done.oid);
            if done.pulled && current().as_deref() == Some(root) {
                emit("geode:git-pulled", json!({"cloudCopies": done.cloud_copies}));
            }
        }
        Err(e) => eprintln!("[respaldo] falló, el cuaderno sigue local: {}", backup_error(e)),
    }
}
pub fn push_later(root: PathBuf) {
    std::thread::spawn(move || {
        auto_push(&root);
        state().refresh_inbox.store(true, Relaxed); // que la ventana vea el respaldo al día
    });
}

/// Crea el repositorio privado del cuaderno, si no tiene, y sube todo.
pub fn first_backup(root: &Path) -> Result<()> {
    let run = || -> Result<()> {
        let token = settings::secret(Secret::Github).ok_or(Http { status: 401, body: String::new() })?;
        let remote = match git::get_remote(root) {
            Some(r) => r,
            None => {
                // El nombre no lo elige la persona: si está tomado se prueba con otro.
                let base = fsx::github_repo_slug(&Vault::open(root)?.name());
                let mut n = 1;
                let url = loop {
                    let name = if n == 1 { base.clone() } else { format!("{base}-{n}") };
                    match github::create_repo(&token, &name, true) {
                        Err(e) if n < 20 && classify_backup(&e) == Backup::NameTaken => n += 1,
                        other => break other?,
                    }
                };
                git::set_remote(root, &url)?;
                url
            }
        };
        ensure_version(root)?;
        let (branch, oid) = git::push(root, &normalize_remote(&remote), &token)?;
        settings::set_pushed(&key(root), &branch, &oid)
    };
    run().map_err(backup_error)
}
/// Que haya al menos una versión: no se puede subir una rama vacía.
pub fn ensure_version(root: &Path) -> Result<()> {
    if !git::has_commits(root) {
        git::commit(root, &t("Primera versión"))?;
    }
    Ok(())
}

// ── Bandeja de entrada ─────────────────────────────────────────────────────────────

pub fn inbox_state(v: &Vault) -> Value {
    let config = inbox::config(v);
    json!({"root": key(&v.root), "items": inbox::list(v, &config), "config": config})
}
/// Lo que la IA propone para un archivo. Se recuerda por contenido y proyectos: volver a
/// abrirlo no paga otra llamada.
// ponytail: vive hasta cerrar la app; guardarlo en disco si el costo molesta.
pub fn inbox_ask(v: &Vault, file: &str, mode: &str) -> Result<Value> {
    let config = inbox::config(v);
    let item = inbox::list(v, &config).into_iter().find(|i| i.path == file);
    let item = item.ok_or_else(|| anyhow!(tf("Ese archivo ya no está en la bandeja: {path}", &[("path", file)])))?;
    if config.projects.is_empty() {
        bail!(t("Elegí qué carpetas son proyectos en Ajustes → Bandeja."));
    }
    if !ai::ready() {
        bail!(t("Activá la IA en Ajustes para que Geode proponga cómo ordenarlo."));
    }
    let abs = v.abs(file)?;
    let id = json!([mode, abs, item.version, config.projects]).to_string();
    let slot = lock(&state().drafts).entry(id).or_default().clone();
    let mut answer = lock(&slot); // si ya se está pidiendo, se espera esa respuesta
    if answer.is_none() {
        let source = String::from_utf8_lossy(&std::fs::read(&abs)?).into_owned();
        let provider = Provider::current()?;
        let ask = |system: &str, user: &str| {
            let talk = [ai::Turn { role: "user".into(), text: user.into() }];
            provider.converse(system, &talk, &Stop::after(180)).map_err(|e| {
                eprintln!("[bandeja] falló la IA: {e}");
                provider.error(e, Some(t("La IA no pudo leer el archivo. Revisá el modelo y el saldo en Ajustes → IA y probá de nuevo.")))
            })
        };
        *answer = Some(if mode == "file" {
            json!({"project": inbox::suggest(&source, &config.projects, &ask)?})
        } else {
            json!({"proposal": inbox::classify(&source, &config.projects, &ask)?, "date": inbox::date_of(&abs)?})
        });
    }
    let mut out = answer.clone().unwrap_or_default();
    out["version"] = item.version.into();
    Ok(out)
}
pub fn inbox_apply(v: &Vault, file: &str, version: &str, action: Action) -> Result<inbox::Done> {
    let config = inbox::config(v);
    if inbox::list(v, &config).iter().any(|i| i.path == file) && inbox::version_of(&v.abs(file)?)? != version {
        bail!(t("El archivo cambió desde que se leyó. Volvé a leerlo antes de guardar."));
    }
    let done = inbox::apply(v, &config, file, action)?;
    push_later(v.root.clone());
    Ok(done)
}

/// En automático, cuánto tiene que llevar quieto un archivo: otro programa puede seguir escribiéndolo.
const QUIET_MS: f64 = 30_000.;

/// Ordena un archivo solo, si está activado y la IA no tiene dudas.
fn inbox_auto(v: &Vault, tried: &Mutex<HashSet<String>>) -> Result<()> {
    let config = inbox::config(v);
    if !config.auto || config.projects.is_empty() {
        return Ok(());
    }
    let id = |i: &inbox::Item| format!("{}|{}|{}", key(&v.root), i.path, i.version);
    let quiet = |i: &inbox::Item| fsx::now_ms() as f64 - i.arrived > QUIET_MS && !lock(tried).contains(&id(i));
    let Some(next) = inbox::list(v, &config).into_iter().find(quiet) else { return Ok(()) };
    if !ai::ready() {
        return Ok(());
    }
    // Si queda esperando o falla no se vuelve a pedir: decide la persona.
    lock(tried).insert(id(&next));
    let found = inbox_ask(v, &next.path, &config.mode)?;
    let action = if config.mode == "file" {
        let Some(folder) = found["project"].as_str() else { return Ok(()) };
        Action::Move(folder.into())
    } else {
        let proposal: inbox::Proposal = serde_json::from_value(found["proposal"].clone())?;
        if proposal.topics.is_empty() || proposal.topics.iter().any(|x| x.project.is_none()) {
            return Ok(());
        }
        Action::Split(proposal)
    };
    if inbox::config(v) != config {
        return Ok(()); // cambió los ajustes mientras tanto
    }
    let done = inbox_apply(v, &next.path, found["version"].as_str().unwrap_or_default(), action)?;
    if current().as_ref() == Some(&v.root) {
        let paths: Vec<_> = done.notes.into_iter().chain([done.saved]).collect();
        emit("geode:vault-external-change", json!({"paths": paths, "author": t("La bandeja")}));
    }
    Ok(())
}

/// Nota rápida: va a la bandeja del cuaderno abierto, con la fecha y su primera línea de
/// nombre. Devuelve la ruta.
pub fn quick_note(text: &str) -> Result<String> {
    let text = text.trim();
    if text.is_empty() {
        bail!("La nota está vacía");
    }
    let v = current().ok_or_else(|| anyhow!("No hay un cuaderno abierto. Abrí Geode y elegí uno."))?;
    let v = Vault::open(&v)?;
    let title = inbox::file_title(text.lines().next().unwrap_or_default().trim_start_matches(['#', ' ']), 60);
    let stem = format!("{} {title}", chrono::Local::now().format("%Y-%m-%d %H.%M"));
    let path = inbox::free_path(&v, &format!("{}/{}", inbox::config(&v).inbox, stem.trim()));
    v.create_note_at(&path, &format!("{text}\n"))?;
    emit("geode:vault-external-change", json!({"paths": [path], "author": "Eco"}));
    Ok(path)
}

// ── Lo que se mira cada tanto ──────────────────────────────────────────────────────

/// Se sondea: `fs.watch` no es confiable en todos los sistemas ni en carpetas de la nube.
pub fn watch() {
    let mut seen: HashMap<PathBuf, f64> = HashMap::new();
    let (mut last, mut resumed) = (Value::Null, None);
    let tried: Arc<Mutex<HashSet<String>>> = Default::default();
    let busy: Arc<AtomicBool> = Default::default();
    loop {
        std::thread::sleep(Duration::from_millis(1500));

        let due = lock(&state().next_snapshot).is_some_and(|at| Instant::now() >= at);
        if due {
            restart_cadence();
            std::thread::spawn(|| snapshot_and_push(true));
        }
        let Some(v) = current().and_then(|r| Vault::open(&r).ok()) else { continue };

        // Lo que escribió una IA desde el servidor de memoria, que es otro proceso.
        let file = v.root.join(".geode/external-change.json");
        let at = ms_of(std::fs::metadata(&file).and_then(|m| m.modified()));
        // La primera vez solo se registra: lo viejo ya está en disco.
        if seen.insert(v.root.clone(), at).is_some_and(|before| before != at) {
            let raw: Value = std::fs::read(&file).ok().and_then(|r| serde_json::from_slice(&r).ok()).unwrap_or_default();
            let author = raw["author"].as_str().map_or_else(|| t("IA"), Into::into);
            emit("geode:vault-external-change", json!({"paths": settings::strings(&raw["paths"]), "author": author}));
            push_later(v.root.clone());
        }

        if resumed.as_ref() != Some(&v.root) {
            resumed = Some(v.root.clone());
            if let Err(e) = inbox::resume(&v) {
                eprintln!("[bandeja] no se pudo retomar lo que quedó a medias: {e}");
            }
        }
        let now = inbox_state(&v);
        if (state().refresh_inbox.swap(false, Relaxed) || now != last) && current().as_ref() == Some(&v.root) {
            emit("geode:inbox-changed", &now);
            last = now;
        }
        if !busy.swap(true, Relaxed) {
            let (tried, busy) = (tried.clone(), busy.clone());
            std::thread::spawn(move || {
                if let Err(e) = inbox_auto(&v, &tried) {
                    eprintln!("[bandeja] el modo automático no pudo: {e}");
                }
                busy.store(false, Relaxed);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quick_note_lands_in_the_inbox_and_is_versioned_on_exit() {
        let data = tempfile::tempdir().unwrap();
        settings::init(data.path().into());
        assert!(quick_note("algo").is_err()); // sin cuaderno abierto
        let dir = tempfile::tempdir().unwrap();
        open(dir.path()).unwrap();
        let one = quick_note("# Llamar: a/Marta?\n\ndetalle\n").unwrap();
        let two = quick_note("# Llamar: a/Marta?\n\notra").unwrap();
        assert!(one.starts_with("Bandeja/") && one != two); // nunca pisa
        let v = vault().unwrap();
        assert_eq!(v.read_note(&one).unwrap(), "# Llamar: a/Marta?\n\ndetalle\n");
        assert!(quick_note(" \n ").is_err());
        assert!(snapshot(false).is_some());
        assert!(snapshot(false).is_none()); // sin cambios no hay versión nueva
        assert!(git::changes(dir.path()).unwrap().is_empty());
        assert!(known("C:/Windows").is_err());
        close();
    }

    #[test]
    fn only_the_offered_cadences_count() {
        assert_eq!(cadence(&json!({})), Some(10));
        assert_eq!(cadence(&json!({"snapshots": {"cadenceMinutes": 5}})), Some(5));
        assert_eq!(cadence(&json!({"snapshots": {"cadenceMinutes": null}})), None);
        assert_eq!(cadence(&json!({"snapshots": {"cadenceMinutes": 7}})), None);
    }
}
