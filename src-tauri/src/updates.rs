//! Actualizaciones desde los releases de GitHub. La versión nueva se busca y se descarga sola;
//! se instala recién cuando la persona lo pide. Tauri comprueba la firma de lo que bajó contra
//! la clave pública de tauri.conf.json: un archivo ajeno nunca llega a instalarse.

use crate::core::{emit, lock};
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::sync::Mutex;
use std::time::Duration;
use tauri::AppHandle;
use tauri_plugin_updater::{Update, UpdaterExt};

const EVERY: Duration = Duration::from_secs(6 * 60 * 60);

struct State {
    /// Los de `UpdateState` en src/shared/ipc.ts.
    status: &'static str,
    version: Option<String>,
    /// Descargada y con la firma comprobada: falta instalarla.
    ready: Option<(Update, Vec<u8>)>,
}
static STATE: Mutex<State> = Mutex::new(State { status: "idle", version: None, ready: None });

pub fn state() -> Value {
    let s = lock(&STATE);
    json!({"status": s.status, "version": s.version})
}
fn set(status: &'static str, version: Option<String>) {
    {
        let mut s = lock(&STATE);
        (s.status, s.version) = (status, version);
    }
    emit("geode:update-changed", state());
}

/// Las compiladas a mano no tienen contra qué compararse, y en Linux solo el AppImage
/// sabe reemplazarse a sí mismo.
fn supported(app: &AppHandle) -> bool {
    let signed = app.config().plugins.0.get("updater").is_some_and(|u| u["pubkey"].as_str().is_some_and(|k| !k.is_empty()));
    signed && !cfg!(debug_assertions) && (!cfg!(target_os = "linux") || std::env::var_os("APPIMAGE").is_some())
}

/// Busca al abrir y después cada pocas horas.
pub fn watch(app: AppHandle) {
    if !supported(&app) {
        return set("unsupported", None);
    }
    loop {
        check(&app);
        std::thread::sleep(EVERY);
    }
}

/// Empieza a buscar, salvo que ya esté en eso o haya una lista. Lo que pasa después llega por eventos.
pub fn check(app: &AppHandle) -> Value {
    {
        let mut s = lock(&STATE);
        if matches!(s.status, "unsupported" | "checking" | "downloading" | "ready") {
            drop(s);
            return state();
        }
        s.status = "checking";
    }
    set("checking", None);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        match download(&app).await {
            Ok(None) => set("latest", None),
            Ok(Some((update, bytes))) => {
                let version = update.version.clone();
                lock(&STATE).ready = Some((update, bytes));
                set("ready", Some(version));
            }
            Err(e) => {
                eprintln!("[actualizar] {e}");
                set("error", None);
            }
        }
    });
    state()
}
async fn download(app: &AppHandle) -> Result<Option<(Update, Vec<u8>)>> {
    let updater = app.updater_builder().timeout(Duration::from_secs(30)).build()?;
    let Some(mut update) = updater.check().await? else { return Ok(None) };
    set("downloading", Some(update.version.clone()));
    update.timeout = Some(Duration::from_secs(30 * 60));
    let bytes = update.download(|_, _| {}, || {}).await?;
    Ok(Some((update, bytes)))
}

/// Guarda una versión, instala y vuelve a abrir. En Windows el instalador cierra la app acá mismo.
pub fn install(app: &AppHandle) -> Result<()> {
    let Some((update, bytes)) = lock(&STATE).ready.take() else { bail!("no hay una versión descargada") };
    crate::wind_down(app);
    if let Err(e) = update.install(&bytes) {
        lock(&STATE).ready = Some((update, bytes)); // se puede volver a intentar
        return Err(anyhow!("{}: {e}", crate::i18n::t("No se pudo instalar la actualización")));
    }
    app.restart()
}
