//! Eco: transcribe lo que suena en el equipo y el micrófono, y vive en una barra contra el
//! borde de la pantalla. Es la app Eco dentro de Geode: la transcripción terminada y la nota
//! rápida caen en la bandeja del cuaderno abierto.

mod audio;
pub mod edge;
mod store;
mod stt;

use crate::{asr, core, inbox};
use audio::{AppAudio, Source};
use serde::Serialize;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering::Relaxed},
};
use std::time::{Duration, Instant};
use store::{Entry, Settings};
use tauri::{AppHandle, Emitter, Manager, State};

/// Para distinguir la de desarrollo cuando está abierta junto a la instalada.
pub const NAME: &str = if cfg!(debug_assertions) { "Geode (desarrollo)" } else { "Geode" };

/// Cuánto tiene que estar callada una app vigilada para dar la sesión por terminada.
const IDLE_STOP: Duration = Duration::from_secs(20);

pub struct Eco {
    dir: PathBuf,
    default_folder: PathBuf,
    settings: Mutex<Settings>,
    active: Mutex<Option<Active>>,
    zone: Mutex<edge::Zone>,
    /// Para buscar iconos sin volver a preguntarle a Windows, que tarda un segundo.
    installed: Mutex<Option<Vec<audio::Installed>>>,
}

#[derive(Clone, Serialize)]
struct Active {
    id: i64,
    app: String,
    pid: Option<u32>,
    auto: bool,
    #[serde(skip)]
    stop: Arc<AtomicBool>,
    mic_muted: Arc<AtomicBool>,
    mic: bool,
}

type Res<T = ()> = Result<T, String>;
fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

impl Eco {
    fn sessions(&self) -> PathBuf {
        self.dir.join("sesiones")
    }
    /// Dónde se guardan los archivos Markdown: si no se eligió otra, la bandeja del cuaderno.
    fn folder(&self) -> PathBuf {
        match self.settings.lock().unwrap().folder.as_str() {
            "" => core::vault().and_then(|v| v.abs(&inbox::config(&v).inbox)).unwrap_or_else(|_| self.default_folder.clone()),
            f => f.into(),
        }
    }
}

/// La UI vuelve a pedir el estado con cada aviso.
pub fn changed(app: &AppHandle) {
    let eco = app.state::<Eco>();
    let label = match &*eco.active.lock().unwrap() {
        Some(a) => format!("{NAME} · escuchando {}", a.app),
        None => NAME.into(),
    };
    if let Some(tray) = app.tray_by_id("main") {
        let _ = tray.set_tooltip(Some(label));
    }
    let _ = app.emit("changed", ());
}
fn notify_error(app: &AppHandle, message: impl std::fmt::Display) {
    let _ = app.emit("problem", message.to_string());
}
/// Asoma la barra. `event`: "open", o "quick-note" para escribir directo.
pub fn show(app: &AppHandle, event: &str) {
    if let Some(w) = app.get_webview_window("eco") {
        let _ = w.set_focus();
        let _ = app.emit_to("eco", event, ());
    }
}
/// Corta la sesión en curso y espera a que se guarde. Para salir sin perder el final.
pub fn finish(app: &AppHandle) {
    let eco = app.state::<Eco>();
    stop(app.state());
    let start = Instant::now();
    while eco.active.lock().unwrap().is_some() && start.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// La misma API key que la IA de Geode.
fn stt_key() -> Option<String> {
    let stored = crate::settings::secret(crate::settings::Secret::OpenRouter);
    stored.or_else(|| std::env::var("OPENROUTER_API_KEY").ok()).filter(|k| !k.is_empty())
}

// ── Sesiones ─────────────────────────────────────────────────────────────────

fn start_session(app: &AppHandle, name: String, source: Option<Source>, auto: bool) -> anyhow::Result<()> {
    let eco = app.state::<Eco>();
    let local = asr::engine() == asr::Engine::Local;
    anyhow::ensure!(!local || asr::status()["ready"] == true, "Falta descargar la transcripción. Se hace una sola vez, en Ajustes.");
    let key = if local { None } else { stt_key() };
    anyhow::ensure!(local || key.is_some(), "Falta la API key de OpenRouter. Cargala en Ajustes.");
    let settings = eco.settings.lock().unwrap().clone();
    let mic = settings.capture_mic || source.is_none();
    let active = Active {
        id: now(),
        app: name.clone(),
        pid: match source {
            Some(Source::App(pid)) => Some(pid),
            _ => None,
        },
        auto,
        stop: Default::default(),
        mic_muted: Default::default(),
        mic,
    };
    {
        let mut slot = eco.active.lock().unwrap();
        anyhow::ensure!(slot.is_none(), "Ya hay una sesión en curso");
        store::append(&eco.sessions(), active.id, &Entry::Start { at: active.id, app: name })?;
        *slot = Some(active.clone());
    }

    let url = std::env::var("ECO_STT_URL").unwrap_or_else(|_| stt::endpoint());
    let config = stt::config(&settings.language, &settings.keyterms);
    let mut tasks = tokio::task::JoinSet::new();
    for source in source.into_iter().chain(mic.then_some(Source::Mic)) {
        let me = matches!(source, Source::Mic);
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let muted = if me { active.mic_muted.clone() } else { Default::default() };
        let handle = app.clone();
        audio::spawn(source, active.stop.clone(), muted, tx, move |e| {
            notify_error(&handle, format!("No se pudo capturar audio ({e}). Reintentando."));
        });
        let (app, id, stop) = (app.clone(), active.id, active.stop.clone());
        let (url, key, config) = (url.clone(), key.clone(), config.clone());
        tasks.spawn_on(
            async move {
                let interim = {
                    let app = app.clone();
                    move |text: &str| {
                        let _ = app.emit("interim", json!({"id": id, "me": me, "text": text}));
                    }
                };
                let segment = {
                    let (app, dir) = (app.clone(), app.state::<Eco>().sessions());
                    move |at, text| {
                        let entry = Entry::Segment { at, me, text };
                        if let Err(e) = store::append(&dir, id, &entry) {
                            notify_error(&app, format!("No se pudo guardar la transcripción: {e}"));
                        }
                        let _ = app.emit("segment", json!({"id": id, "entry": entry}));
                    }
                };
                let result = match key {
                    Some(key) => {
                        stt::run(url, key, config, rx, |event| match event {
                            stt::Event::Interim(text) => interim(&text),
                            stt::Event::Final { at, text } => segment(at, text),
                            stt::Event::Warning(w) => notify_error(&app, w),
                        })
                        .await
                    }
                    None => {
                        let listen = move || {
                            asr::listen(rx, |event| match event {
                                asr::Live::Speaking(yes) => interim(if yes { "…" } else { "" }),
                                asr::Live::Phrase { at, text } => segment(at, text),
                            })
                        };
                        tokio::task::spawn_blocking(listen).await.map_err(Into::into).flatten()
                    }
                };
                if let Err(e) = result {
                    notify_error(&app, e);
                    stop.store(true, Relaxed);
                }
            },
            tauri::async_runtime::handle().inner(),
        );
    }

    let app = app.clone();
    changed(&app);
    tauri::async_runtime::spawn(async move {
        while tasks.join_next().await.is_some() {}
        let eco = app.state::<Eco>();
        let dir = eco.sessions();
        let spoke = store::read(&dir, active.id).is_ok_and(|e| {
            e.iter().any(|e| matches!(e, Entry::Segment { .. }))
        });
        let saved = if spoke {
            store::append(&dir, active.id, &Entry::End { at: now() }).and_then(|()| {
                store::export(&dir, active.id, &eco.folder()).map(|file| arrived(&file)).map_err(|e| {
                    anyhow::anyhow!("No se pudo guardar el archivo ({e}). La transcripción sigue en Eco: abrila y tocá «Guardar archivo».")
                })
            })
        } else {
            store::delete(&dir, active.id)
        };
        if let Err(e) = saved {
            notify_error(&app, e);
        }
        *eco.active.lock().unwrap() = None;
        changed(&app);
    });
    Ok(())
}

/// Si el archivo cayó en el cuaderno abierto, que aparezca en la lista de Geode.
fn arrived(file: &std::path::Path) {
    let Ok(v) = core::vault() else { return };
    if file.starts_with(&v.root) {
        let path = crate::fsx::relative(&v.root, file);
        core::emit("geode:vault-external-change", json!({"paths": [path], "author": "Eco"}));
    }
}

/// Arranca y corta sesiones según lo que hagan las aplicaciones vigiladas.
fn watch(app: AppHandle) {
    let mut last_seen = Instant::now();
    // Si el usuario corta a mano, no volver a arrancar hasta que esa app termine.
    let mut dismissed: Option<String> = None;
    let mut current: Option<String> = None;
    loop {
        std::thread::sleep(Duration::from_secs(2));
        let eco = app.state::<Eco>();
        let settings = eco.settings.lock().unwrap().clone();
        let active = eco.active.lock().unwrap().clone();

        if let Some(a) = &active
            && a.pid.is_some_and(|pid| !audio::pid_alive(pid))
        {
            a.stop.store(true, Relaxed);
        }
        if !settings.auto_capture && active.as_ref().is_none_or(|a| !a.auto) {
            continue;
        }
        let Ok(apps) = audio::active_apps() else { continue };
        let in_use = |name: &str| in_use(&settings, &apps, name);

        if let Some(a) = active {
            if a.auto {
                if in_use(&a.app).is_some() {
                    last_seen = Instant::now();
                } else if last_seen.elapsed() > IDLE_STOP {
                    a.stop.store(true, Relaxed);
                }
                current = Some(a.app);
            }
            continue;
        }
        // Terminó una sesión automática y la app sigue en uso: la cortó el usuario (o un error).
        if let Some(name) = current.take() {
            dismissed = Some(name);
        }
        if dismissed.as_deref().is_some_and(|n| in_use(n).is_none()) {
            dismissed = None;
        }
        let next = settings.watched.iter().find_map(|w| in_use(&w.name));
        if let Some(found) = next.filter(|a| dismissed.as_deref() != Some(a.name.as_str())) {
            last_seen = Instant::now();
            // start_session necesita estar dentro del runtime.
            let result = tauri::async_runtime::block_on(async {
                start_session(&app, found.name.clone(), Some(Source::App(found.pid)), true)
            });
            if let Err(e) = result {
                notify_error(&app, e);
                dismissed = Some(found.name.clone());
            }
        }
    }
}

fn in_use<'a>(settings: &Settings, apps: &'a [AppAudio], name: &str) -> Option<&'a AppAudio> {
    let rule = settings.watched.iter().find(|w| w.name.eq_ignore_ascii_case(name))?;
    apps.iter().find(|a| {
        a.name.eq_ignore_ascii_case(name) && (a.mic || (a.playing && !rule.calls_only))
    })
}

// ── Comandos de la UI ────────────────────────────────────────────────────────

#[tauri::command]
pub fn get_state(eco: State<Eco>) -> Value {
    json!({
        "active": *eco.active.lock().unwrap(),
        "settings": *eco.settings.lock().unwrap(),
        "folder": eco.folder(),
        "vault": core::vault().ok().map(|v| v.name()),
        "has_key": stt_key().is_some(),
        "asr": asr::status(),
        "version": env!("CARGO_PKG_VERSION"),
    })
}

#[tauri::command]
pub async fn list_apps() -> Res<Vec<AppAudio>> {
    let apps = tauri::async_runtime::spawn_blocking(audio::active_apps);
    apps.await.map_err(text)?.map_err(text)
}

#[tauri::command]
pub async fn list_installed() -> Res<Vec<audio::Installed>> {
    let apps = tauri::async_runtime::spawn_blocking(audio::installed_apps);
    apps.await.map_err(text)?.map_err(text)
}

/// PNG con el icono de una aplicación; vacío si no se encontró. Queda guardado, así las
/// sesiones viejas lo muestran aunque la aplicación esté cerrada.
// ponytail: si la aplicación cambia de icono queda el anterior; borrar la carpeta `iconos` lo renueva.
#[tauri::command]
pub async fn app_icon(app: AppHandle, name: String) -> Res<tauri::ipc::Response> {
    let find = move || {
        // El nombre termina en una ruta: que no pueda salir de la carpeta.
        if name.contains(['/', '\\', ':']) || name.starts_with('.') {
            return vec![];
        }
        let eco = app.state::<Eco>();
        let file = eco.dir.join("iconos").join(format!("{name}.png"));
        if let Ok(png) = std::fs::read(&file) {
            return png;
        }
        // Primero el del menú Inicio: el ejecutable de una app de la Store puede no traer icono.
        let from_menu = || {
            let mut installed = eco.installed.lock().unwrap();
            if installed.is_none() {
                *installed = audio::installed_apps().ok();
            }
            let app = installed.as_ref()?.iter().find(|a| a.name.eq_ignore_ascii_case(&name))?;
            audio::icon(&format!("shell:AppsFolder\\{}", app.id)).ok()
        };
        let found = from_menu().or_else(|| audio::icon(&audio::running_path(&name)?).ok());
        if let Some(png) = &found {
            let _ = std::fs::create_dir_all(eco.dir.join("iconos")).and_then(|()| std::fs::write(&file, png));
        }
        found.unwrap_or_default()
    };
    let png = tauri::async_runtime::spawn_blocking(find).await.map_err(text)?;
    Ok(tauri::ipc::Response::new(png))
}

/// `pid`: 0 = todo el equipo, null = solo el micrófono.
#[tauri::command]
pub async fn start(app: AppHandle, name: String, pid: Option<u32>) -> Res {
    let source = pid.map(|p| if p == 0 { Source::System } else { Source::App(p) });
    start_session(&app, name, source, false).map_err(text)
}

#[tauri::command]
pub fn stop(eco: State<Eco>) {
    if let Some(a) = &*eco.active.lock().unwrap() {
        a.stop.store(true, Relaxed);
    }
}

#[tauri::command]
pub fn mute_mic(app: AppHandle, eco: State<Eco>, muted: bool) {
    if let Some(a) = &*eco.active.lock().unwrap() {
        a.mic_muted.store(muted, Relaxed);
    }
    changed(&app);
}

#[tauri::command]
pub async fn list_sessions(eco: State<'_, Eco>) -> Res<Vec<store::Summary>> {
    store::list(&eco.sessions()).map_err(text)
}

#[tauri::command]
pub fn get_session(eco: State<Eco>, id: i64) -> Res<Vec<Entry>> {
    store::read(&eco.sessions(), id).map_err(text)
}

#[tauri::command]
pub fn delete_session(app: AppHandle, eco: State<Eco>, id: i64) -> Res {
    if eco.active.lock().unwrap().as_ref().is_some_and(|a| a.id == id) {
        return Err("La sesión está en curso".into());
    }
    store::delete(&eco.sessions(), id).map_err(text)?;
    changed(&app);
    Ok(())
}

/// Para las sesiones sin archivo: falló al guardar, o Eco se cerró de golpe.
#[tauri::command]
pub fn export_session(app: AppHandle, eco: State<Eco>, id: i64) -> Res {
    if eco.active.lock().unwrap().as_ref().is_some_and(|a| a.id == id) {
        return Err("La sesión está en curso".into());
    }
    arrived(&store::export(&eco.sessions(), id, &eco.folder()).map_err(text)?);
    changed(&app);
    Ok(())
}

/// Abre el archivo de una sesión o, sin `id`, la carpeta.
#[tauri::command]
pub fn open_file(eco: State<Eco>, id: Option<i64>) -> Res {
    let path = match id {
        None => {
            let folder = eco.folder();
            std::fs::create_dir_all(&folder).map_err(text)?;
            folder
        }
        Some(id) => {
            let entries = store::read(&eco.sessions(), id).map_err(text)?;
            let saved = entries.into_iter().rev().find_map(|e| match e {
                Entry::Saved { path } => Some(PathBuf::from(path)),
                _ => None,
            });
            saved.filter(|p| p.exists()).ok_or(
                "El archivo ya no está en esa carpeta: se movió o se borró. La transcripción sigue en Eco.",
            )?
        }
    };
    #[cfg(windows)]
    let mut command = {
        use std::os::windows::process::CommandExt;
        let mut c = std::process::Command::new("explorer");
        c.raw_arg(format!("\"{}\"", path.display())); // explorer corta en las comas si no va entre comillas
        c
    };
    #[cfg(not(windows))]
    let mut command = {
        let mut c = std::process::Command::new("open");
        c.arg(path);
        c
    };
    command.spawn().map(drop).map_err(text)
}

#[tauri::command]
pub async fn choose_folder(window: tauri::WebviewWindow, eco: State<'_, Eco>) -> Res<Option<PathBuf>> {
    let dialog = rfd::AsyncFileDialog::new().set_parent(&window).set_directory(eco.folder());
    Ok(dialog.pick_folder().await.map(|f| f.path().to_owned()))
}

#[tauri::command]
pub fn save_settings(app: AppHandle, eco: State<Eco>, settings: Settings) -> Res {
    settings.save(&eco.dir.join("ajustes.json")).map_err(text)?;
    *eco.settings.lock().unwrap() = settings;
    changed(&app);
    Ok(())
}

/// Qué parte de la ventana ocupa Eco ahora.
#[tauri::command]
pub fn set_zone(eco: State<Eco>, zone: edge::Zone) {
    *eco.zone.lock().unwrap() = zone;
}

#[tauri::command]
pub fn set_key(app: AppHandle, key: String) -> Res {
    crate::settings::set_secret(crate::settings::Secret::OpenRouter, &key).map_err(text)?;
    changed(&app);
    Ok(())
}

/// Elegir con qué se transcribe y bajar o quitar el modelo local.
#[tauri::command]
pub async fn asr(app: AppHandle, action: String, value: Option<String>) -> Res {
    let work = move || crate::ipc::asr_call(&action, value.as_deref());
    tauri::async_runtime::spawn_blocking(work).await.map_err(text)?.map_err(text)?;
    changed(&app);
    Ok(())
}

/// Guarda una nota en la bandeja del cuaderno abierto. Devuelve la ruta.
#[tauri::command]
pub async fn quick_note(text: String) -> Res<String> {
    let save = move || core::quick_note(&text);
    tauri::async_runtime::spawn_blocking(save).await.map_err(self::text)?.map_err(self::text)
}
#[tauri::command]
pub fn open_geode(app: AppHandle) {
    crate::show_main(&app);
}

pub fn setup(app: &AppHandle) -> anyhow::Result<()> {
    let dir = crate::settings::dir().join("eco");
    std::fs::create_dir_all(dir.join("sesiones"))?;
    let settings = Settings::load(&dir.join("ajustes.json"))?;
    app.manage(Eco {
        dir,
        default_folder: app.path().document_dir()?.join("Eco"),
        settings: Mutex::new(settings),
        active: Default::default(),
        zone: Default::default(),
        installed: Default::default(),
    });
    let handle = app.clone();
    std::thread::spawn(move || watch(handle));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watched_apps_start_only_when_they_should() {
        let app = |playing, mic| AppAudio { name: "chrome.exe".into(), pid: 1, playing, mic };
        let mut s = Settings {
            watched: vec![store::Watched { name: "Chrome.exe".into(), calls_only: true }],
            ..Default::default()
        };
        assert!(in_use(&s, &[app(true, false)], "chrome.exe").is_none()); // un video no es una llamada
        assert!(in_use(&s, &[app(true, true)], "chrome.exe").is_some());
        s.watched[0].calls_only = false;
        assert!(in_use(&s, &[app(true, false)], "chrome.exe").is_some());
        assert!(in_use(&s, &[app(false, false)], "chrome.exe").is_none());
        assert!(in_use(&s, &[app(true, true)], "otra.exe").is_none());
    }
}
