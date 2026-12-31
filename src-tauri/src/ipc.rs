//! Todo lo que la ventana le puede pedir a Rust. Un solo comando reparte por canal: los
//! nombres y las formas son el contrato de src/shared/ipc.ts, el mismo de Geode. Lo que
//! llega de la ventana se valida acá.

use crate::ai::{self, Provider, Stop, Turn};
use crate::ai_cli::{self, Engine};
use crate::core::{self, emit, lock, state};
use crate::fsx::with_lock_or_proceed;
use crate::i18n::{locale, set_pref, t, tf};
use crate::links::{display_name, is_note_path};
use crate::net::{backup_error, human};
use crate::settings::{self, Secret, secret, set_secret};
use crate::vault::{Vault, create_local, move_to_vault};
use crate::{agent, asr, attachments, dictation, drafts, git, github, inbox, meaning, plugins, sessions, shortcuts, spell, updates};
use anyhow::{Context, Result, anyhow, bail};
use base64::Engine as _;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use tauri::{Manager, WebviewWindow};

/// Los argumentos de un pedido, por posición.
struct Args(Vec<Value>);
impl Args {
    fn raw(&mut self, i: usize) -> Value {
        self.0.get_mut(i).map(Value::take).unwrap_or_default()
    }
    fn opt(&self, i: usize) -> Option<&str> {
        self.0.get(i).and_then(Value::as_str)
    }
    fn str(&self, i: usize) -> Result<&str> {
        self.opt(i).context("argumento inválido")
    }
    fn yes(&self, i: usize) -> bool {
        self.0.get(i).is_some_and(|v| v == true)
    }
}

#[tauri::command]
pub async fn ipc(window: WebviewWindow, channel: String, args: Vec<Value>) -> Result<Value, String> {
    if window.label() != "main" {
        return Err("no permitido".into());
    }
    let work = move || handle(Some(&window), &channel, Args(args));
    tauri::async_runtime::spawn_blocking(work).await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())
}

fn ok(v: impl serde::Serialize) -> Result<Value> {
    Ok(serde_json::to_value(v)?)
}

fn handle(window: Option<&WebviewWindow>, channel: &str, mut a: Args) -> Result<Value> {
    let name = channel.strip_prefix("geode:").unwrap_or_default();
    match name.split('-').next().unwrap_or_default() {
        "vault" if !["vault-enable-backup", "vault-backup-other"].contains(&name) => vault_call(window, name, a),
        "inbox" => inbox_call(name, a),
        "git" => git_call(name, a),
        "github" | "vault" | "backup" => cloud_call(name, a),
        "ai" => ai_call(name, a),
        "asr" => {
            asr_call(name.trim_start_matches("asr-"), a.opt(0))?;
            Ok(asr::status())
        }
        "window" => {
            let w = window.context("sin ventana")?;
            match name {
                "window-minimize" => w.minimize()?,
                "window-maximize-toggle" if w.is_maximized()? => w.unmaximize()?,
                "window-maximize-toggle" => w.maximize()?,
                "window-close" => w.close()?,
                "window-is-maximized" => return ok(w.is_maximized()?),
                _ => bail!("canal desconocido: {channel}"),
            }
            Ok(Value::Null)
        }
        _ => match name {
            "ping" => ok("pong"),
            "app-info" => ok(json!({
                "appVersion": env!("CARGO_PKG_VERSION"),
                "tauriVersion": tauri::VERSION,
                "webviewVersion": tauri::webview_version().unwrap_or_default(),
                "platform": match std::env::consts::OS { "windows" => "win32", "macos" => "darwin", os => os },
            })),
            "mcp-info" => Ok(match core::current() {
                None => Value::Null,
                Some(root) => json!({
                    "vault": root,
                    "command": std::env::current_exe()?,
                    "args": ["mcp", "--vault", root],
                    "env": {},
                }),
            }),
            "snapshots-get" => Ok(snapshots()),
            "snapshots-set" => {
                // Cualquier valor que no sea una de las opciones es "a mano".
                let minutes = a.raw(0);
                let minutes = if [5, 10, 15, 30].iter().any(|m| minutes == *m) { minutes } else { Value::Null };
                settings::update(|s| s["snapshots"]["cadenceMinutes"] = minutes)?;
                core::restart_cadence();
                Ok(snapshots())
            }
            "snapshots-set-ai-titles" => {
                settings::set("snapshots", "aiTitles", a.yes(0).into())?;
                Ok(snapshots())
            }
            "advanced-get" => ok(json!({"enabled": settings::load()["advanced"]["enabled"] == true})),
            "advanced-set" => {
                settings::set("advanced", "enabled", a.yes(0).into())?;
                ok(json!({"enabled": a.yes(0)}))
            }
            "tour-get" | "tour-set" => {
                if let Some(s) = a.opt(0).filter(|s| ["unseen", "started", "seen"].contains(s)) {
                    settings::set("tour", "state", s.into())?;
                }
                ok(json!({"state": settings::load()["tour"]["state"].as_str().unwrap_or("unseen")}))
            }
            "i18n-get" | "i18n-set" => {
                if name == "i18n-set" {
                    let pref = a.opt(0).filter(|p| ["es", "en"].contains(p)).map(String::from);
                    set_pref(pref.as_deref().unwrap_or("system"));
                    settings::update(|s| s["language"] = pref.into())?;
                }
                ok(json!({"pref": settings::load()["language"].as_str().unwrap_or("system"), "locale": locale()}))
            }
            "dictation-status" => {
                dictation::status(window.context("sin ventana")?.app_handle(), a.raw(0));
                Ok(Value::Null)
            }
            "dictation-get-shortcut" => ok(dictation::registered().then(|| shortcuts::label(&shortcuts::current("dictation")))),
            "shortcuts-get" => Ok(shortcuts::state(dictation::registered())),
            "shortcuts-set" => {
                let app = window.context("sin ventana")?.app_handle().clone();
                shortcuts::set(a.str(0)?, a.opt(1), |accel| dictation::register(&app, accel))?;
                let now = shortcuts::state(dictation::registered());
                emit("geode:shortcuts-changed", &now);
                Ok(now)
            }
            "spell-languages" => ok(spell::languages()),
            "spell-check" => ok(spell::misspelled(settings::strings(&a.raw(0)))?),
            "spell-suggest" => ok(spell::suggest(a.str(0)?)?),
            "spell-add" => ok(spell::add(a.str(0)?)?),
            "update-get" => Ok(updates::state()),
            "update-check" => Ok(updates::check(window.context("sin ventana")?.app_handle())),
            "update-install" => ok(updates::install(window.context("sin ventana")?.app_handle())?),
            "meaning-get" => Ok(meaning::state()),
            "meaning-set" => meaning::configure(&a.raw(0)),
            "meaning-search" => ok(meaning::search(a.str(0)?)?),
            "plugins-catalog" => ok(plugins::catalog()?),
            "plugins-install" => ok(plugins::install(&plugins::dir(), a.str(0)?).and_then(|()| plugins::set_enabled(a.str(0)?, true))?),
            "plugins-uninstall" => {
                plugins::set_enabled(a.str(0)?, false)?;
                ok(plugins::uninstall(&plugins::dir(), a.str(0)?)?)
            }
            "plugins-list" => ok(plugins::list()?),
            "plugins-get-enabled" => Ok(plugins::enabled()),
            "plugins-open-dir" => {
                std::fs::create_dir_all(plugins::dir())?;
                open::that_detached(plugins::dir())?;
                Ok(Value::Null)
            }
            "plugins-set-enabled" => {
                plugins::set_enabled(a.str(0)?, a.yes(1))?;
                ok(plugins::list()?)
            }
            "plugins-read-source" => ok(plugins::read_source(a.str(0)?)?),
            _ => bail!("canal desconocido: {channel}"),
        },
    }
}

fn snapshots() -> Value {
    let s = settings::load();
    json!({"cadenceMinutes": core::cadence(&s), "aiTitles": s["snapshots"]["aiTitles"] == true})
}

// ── Cuadernos y notas ────────────────────────────────────────────────────────────

fn pick_folder(window: Option<&WebviewWindow>, title: &str) -> Option<PathBuf> {
    let mut dialog = rfd::AsyncFileDialog::new().set_title(t(title));
    if let Some(w) = window {
        dialog = dialog.set_parent(w);
    }
    tauri::async_runtime::block_on(dialog.pick_folder()).map(|f| f.path().to_owned())
}
fn documents() -> PathBuf {
    core::APP.get().and_then(|app| app.path().document_dir().ok()).unwrap_or_else(|| settings::dir().join("Documentos"))
}
fn default_location() -> PathBuf {
    documents().join("Geode")
}
/// Dónde crear un cuaderno: la de siempre o una elegida en el diálogo del sistema.
fn location(raw: Option<&str>) -> Result<PathBuf> {
    let asked = raw.filter(|r| !r.is_empty()).map_or_else(default_location, PathBuf::from);
    if asked != default_location() && !lock(&state().picked).contains(&asked) {
        bail!(t("Elegí de nuevo la ubicación del cuaderno."));
    }
    Ok(asked)
}
fn github_token() -> Result<String> {
    secret(Secret::Github).ok_or_else(|| anyhow!(t("Conectá tu cuenta de GitHub en Ajustes")))
}
/// Crea la carpeta con su nota de bienvenida y su primera versión. Si `then` falla no queda
/// un cuaderno a medias (solo se borra lo recién creado).
fn create(name: &str, base: &Path, then: impl FnOnce(&Path) -> Result<()>) -> Result<PathBuf> {
    let root = create_local(name, base)?;
    let made = git::ensure_repo(&root).and_then(|()| core::ensure_version(&root)).and_then(|()| then(&root));
    if let Err(e) = made {
        let _ = std::fs::remove_dir_all(&root);
        return Err(e);
    }
    Ok(root)
}

fn vault_call(window: Option<&WebviewWindow>, name: &str, mut a: Args) -> Result<Value> {
    // Los que no necesitan un cuaderno abierto.
    match name {
        "vault-open" => {
            let Some(dir) = pick_folder(window, "Abrir cuaderno") else { return Ok(Value::Null) };
            let v = Vault::open(&dir)?;
            git::ensure_repo(&v.root)?;
            let mut imported = None;
            // Desde el primer minuto nada de lo que trajo se puede perder.
            if !git::has_commits(&v.root) {
                let notes = v.list_files()?.iter().filter(|p| is_note_path(p)).count();
                let obsidian = v.is_obsidian();
                let message = if obsidian { "Primera versión (importada de Obsidian)" } else { "Primera versión" };
                git::commit(&v.root, &t(message))?;
                imported = Some(json!({"fromObsidian": obsidian, "notes": notes}));
            }
            core::snapshot_and_push(false); // del cuaderno que se deja
            let mut info = core::open(&v.root)?;
            if let Some(i) = imported {
                info["imported"] = i;
            }
            return Ok(info);
        }
        "vault-current" => return Ok(core::vault().map_or(Value::Null, |v| v.info())),
        "vault-list" => {
            let all = settings::known_vaults();
            return Ok(all.iter().filter_map(|r| Some(Vault::open(Path::new(r)).ok()?.info())).collect());
        }
        "vault-switch" => {
            // La versión de seguridad es del cuaderno que se deja: va antes de cambiar.
            core::snapshot_and_push(false);
            return Ok(a.str(0).and_then(core::known).and_then(|r| core::open(&r)).unwrap_or_default());
        }
        "vault-default-location" => return ok(default_location()),
        "vault-pick-location" => {
            let picked = pick_folder(window, "Elegí dónde crear tu cuaderno");
            lock(&state().picked).extend(picked.clone());
            return ok(picked);
        }
        "vault-clone-from-github" => {
            let token = github_token()?;
            let Some(dir) = pick_folder(window, "Elegí una carpeta VACÍA donde clonar el repo") else { return Ok(Value::Null) };
            if std::fs::read_dir(&dir)?.next().is_some() {
                bail!(t("La carpeta no está vacía. Elegí (o creá) una carpeta vacía para clonar."));
            }
            let url = github::normalize_remote(a.str(0)?);
            git::clone(&dir, &url, &token).map_err(backup_error)?;
            git::set_remote(&dir, &url)?;
            core::snapshot_and_push(false);
            return core::open(&dir);
        }
        "vault-create-with-repo" => {
            let token = github_token()?;
            let (name, private) = (a.str(0)?, a.yes(1));
            let root = create(name, &location(a.opt(2))?, |root| {
                let url = github::create_repo(&token, name, private).map_err(backup_error)?;
                git::set_remote(root, &url)
            })?;
            core::snapshot_and_push(false);
            let info = core::open(&root)?;
            core::push_later(root);
            return Ok(info);
        }
        "vault-create-local" => {
            let base = location(a.opt(1))?;
            let root = create(a.str(0)?, &base, |_| Ok(())).map_err(|e| {
                let denied = |e: &std::io::Error| e.kind() == std::io::ErrorKind::PermissionDenied;
                if e.downcast_ref().is_some_and(denied) {
                    human(t("No se pudo crear el cuaderno. Revisá que tengas permiso de escritura en la carpeta."))
                } else {
                    e
                }
            })?;
            let only_list = a.0.get(2).is_some_and(|open| open == false);
            if let Some(now) = core::current().filter(|_| only_list) {
                settings::remember_vault(&core::key(&root))?;
                settings::remember_vault(&core::key(&now))?; // el abierto sigue siendo el último
                return Ok(Vault::open(&root)?.info());
            }
            core::snapshot_and_push(false);
            return core::open(&root);
        }
        "vault-remove" => {
            let root = core::known(a.str(0)?)?;
            let from_disk = a.raw(1)["fromDisk"] == true;
            let active = core::current().as_ref() == Some(&root);
            if active {
                match core::snapshot(false) {
                    // Si va a la papelera es la última oportunidad de respaldar: se espera.
                    Some(r) if from_disk => core::auto_push(&r),
                    Some(r) => core::push_later(r),
                    None => {}
                }
            }
            if from_disk {
                if active {
                    core::close();
                }
                if let Err(e) = trash::delete(&root) {
                    if active {
                        let _ = core::open(&root);
                    }
                    let e = e.to_string();
                    bail!(tf("No se pudo enviar la carpeta a la papelera: {motivo}. El cuaderno sigue en la lista.", &[("motivo", &e)]));
                }
            }
            let next = settings::forget_vault(&core::key(&root))?;
            if active {
                core::close();
                if let Some(next) = next {
                    let _ = core::open(Path::new(&next)); // si esa carpeta ya no está, queda sin cuaderno
                }
            }
            return Ok(core::vault().map_or(Value::Null, |v| v.info()));
        }
        _ => {}
    }

    let v = core::vault()?;
    match name {
        "vault-tree" => ok(v.tree()?),
        "vault-read-note" => ok(v.read_note(a.str(0)?)?),
        "vault-write-note" => {
            let (path, content) = (a.str(0)?, a.str(1)?);
            with_lock_or_proceed(&v.root, "geode:autosave", || v.write_note(path, content)).map(|()| Value::Null)
        }
        "vault-create-note" => ok(v.create_note(a.opt(0).unwrap_or_default())?),
        "vault-create-folder" => ok(v.create_folder(a.opt(0).unwrap_or_default())?),
        "vault-create-note-at" => ok(v.create_note_at(a.str(0)?, a.opt(1).unwrap_or_default())?),
        "vault-duplicate" => ok(v.duplicate(a.str(0)?)?),
        "vault-rename" => {
            v.rename(a.str(0)?, a.str(1)?)?;
            // Ya se renombró: un ajuste que no se pudo guardar no lo convierte en error.
            if let Err(e) = inbox::follow_move(&v, a.str(0)?, a.str(1)?) {
                eprintln!("[bandeja] ajustes sin actualizar: {e}");
            }
            if let Err(e) = drafts::follow_move(&v, a.str(0)?, a.str(1)?) {
                eprintln!("[borradores] sin mover: {e}");
            }
            Ok(Value::Null)
        }
        "vault-delete" => {
            let path = a.str(0)?;
            // Primero una versión: si no se pudo guardar, no se borra.
            let saved = git::commit_under(&v.root, path, &tf("Antes de eliminar \"{name}\"", &[("name", display_name(path))]))?;
            let draft = drafts::discard(&v, path)?;
            v.delete(path)?;
            if saved.is_some() || draft {
                core::push_later(v.root);
            }
            Ok(Value::Null)
        }
        "vault-reveal" => reveal(&v.abs(a.str(0)?)?).map(|()| Value::Null),
        "vault-open-external" => {
            let path = a.str(0)?;
            let known = is_note_path(path) || attachments::is_attachment_path(path); // nunca un ejecutable
            let opened = known && open::that_detached(v.abs(path)?).is_ok();
            opened.then_some(Value::Null).ok_or_else(|| anyhow!(t("No se pudo abrir el archivo con la aplicación del sistema")))
        }
        "vault-move-to" => {
            let to = core::known(a.str(1)?)?;
            drafts::discard(&v, a.str(0)?)?; // el borrador viaja con el historial
            move_to_vault(&v.root, &to, a.str(0)?)?;
            core::push_later(v.root);
            core::push_later(to);
            Ok(Value::Null)
        }
        "vault-search" => ok(v.search(a.opt(0).unwrap_or_default())?),
        "vault-backlinks" => ok(v.backlinks(a.str(0)?)?),
        "vault-tags" => Ok(v.tags()?.into_iter().map(|(tag, count)| json!({"tag": tag, "count": count})).collect()),
        "vault-tasks" => ok(v.tasks()?),
        "vault-views-get" => Ok(v.views()),
        "vault-views-set" => ok(v.set_views(&a.raw(0))?),
        "vault-table" => ok(v.table(a.opt(0).unwrap_or_default(), a.opt(1).unwrap_or_default())?),
        "vault-graph" => v.graph(),
        "vault-draft-get" => ok(drafts::get(&v, a.str(0)?)?),
        "vault-draft-set" => {
            let draft = serde_json::from_value(a.raw(1))?;
            ok(drafts::set(&v, a.str(0)?, draft)?)
        }
        "vault-draft-discard" => ok(drafts::discard(&v, a.str(0)?)?),
        "vault-obsidian-config" => Ok(v.obsidian_config()),
        "vault-bookmarks-get" => ok(v.bookmarks()),
        "vault-bookmarks-set" => ok(v.set_bookmarks(settings::strings(&a.raw(0)))?),
        "vault-save-attachment" => {
            let data = base64::prelude::BASE64_STANDARD.decode(a.str(1)?)?;
            ok(v.save_attachment(a.str(0)?, &data, a.opt(2))?)
        }
        "vault-update-links" => {
            let plan = v.plan_link_updates(a.str(0)?, a.str(1)?)?;
            if !plan.is_empty() {
                // Cambia muchas notas a la vez: que se pueda volver atrás.
                core::snapshot_and_push(false);
                v.apply_link_updates(&plan)?;
            }
            ok(plan.len())
        }
        "vault-export-pdf" => export_pdf(window.context("sin ventana")?, a.opt(0).unwrap_or_default()),
        _ => bail!("canal desconocido: {name}"),
    }
}

/// Muestra un archivo en el explorador del sistema.
fn reveal(path: &Path) -> Result<()> {
    #[cfg(windows)]
    let mut c = {
        use std::os::windows::process::CommandExt;
        let mut c = std::process::Command::new("explorer");
        c.raw_arg(format!("/select,\"{}\"", path.display())); // explorer corta en las comas si no va entre comillas
        c
    };
    #[cfg(target_os = "macos")]
    let mut c = {
        let mut c = std::process::Command::new("open");
        c.arg("-R").arg(path);
        c
    };
    #[cfg(not(any(windows, target_os = "macos")))]
    let mut c = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(path.parent().unwrap_or(path));
        c
    };
    c.spawn()?;
    Ok(())
}

/// Imprime la vista de impresión de la ventana en un archivo que elige la persona.
#[cfg(windows)]
fn export_pdf(window: &WebviewWindow, name: &str) -> Result<Value> {
    let base: String = name.chars().filter(|c| !r#"\/:*?"<>|"#.contains(*c)).collect();
    #[cfg(debug_assertions)] // para las pruebas: sin el diálogo del sistema
    if let Some(file) = std::env::var_os("GEODE_PDF") {
        print_pdf(window, Path::new(&file))?;
        return ok(PathBuf::from(file));
    }
    let base = if base.trim().is_empty() { t("nota") } else { base.trim().into() };
    let dialog = rfd::AsyncFileDialog::new()
        .set_parent(window)
        .set_title(t("Exportar a PDF"))
        .set_directory(documents())
        .set_file_name(format!("{base}.pdf"))
        .add_filter("PDF", &["pdf"]);
    let Some(file) = tauri::async_runtime::block_on(dialog.save_file()) else { return Ok(Value::Null) };
    print_pdf(window, file.path())?;
    ok(file.path())
}
#[cfg(windows)]
fn print_pdf(window: &WebviewWindow, file: &Path) -> Result<()> {
    use webview2_com::{Microsoft::Web::WebView2::Win32::*, PrintToPdfCompletedHandler};
    use windows::core::{HSTRING, Interface};
    let path = HSTRING::from(file);
    let (tx, rx) = std::sync::mpsc::channel::<windows::core::Result<bool>>();
    window.with_webview(move |webview| {
        let done = tx.clone();
        // Los márgenes toman el fondo de la ventana: en papel van blancos.
        let window = webview.controller().cast::<ICoreWebView2Controller2>();
        let paper = window.clone();
        let print = || unsafe {
            let mut before = COREWEBVIEW2_COLOR::default();
            let window = window?;
            window.DefaultBackgroundColor(&mut before)?;
            window.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR { A: 255, R: 255, G: 255, B: 255 })?;
            let core = webview.controller().CoreWebView2()?.cast::<ICoreWebView2_7>()?;
            let options = webview.environment().cast::<ICoreWebView2Environment6>()?.CreatePrintSettings()?;
            options.SetPageWidth(8.27)?; // A4, en pulgadas
            options.SetPageHeight(11.69)?;
            options.SetMarginTop(0.7)?;
            options.SetMarginBottom(0.7)?;
            options.SetMarginLeft(0.7)?;
            options.SetMarginRight(0.7)?;
            options.SetShouldPrintBackgrounds(true)?;
            options.SetShouldPrintHeaderAndFooter(false)?;
            let finished = PrintToPdfCompletedHandler::create(Box::new(move |result, saved| {
                let _ = window.SetDefaultBackgroundColor(before);
                let _ = done.send(result.map(|()| saved));
                Ok(())
            }));
            core.PrintToPdf(&path, &options, &finished)
        };
        if let Err(e) = print() {
            // La ventana no puede quedar blanca si no se llegó a imprimir.
            if let Ok(w) = paper {
                let _ = unsafe { w.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR { A: 255, R: 7, G: 9, B: 12 }) };
            }
            let _ = tx.send(Err(e));
        }
    })?;
    let saved = rx.recv_timeout(std::time::Duration::from_secs(120)).context("la exportación no terminó")??;
    if saved { Ok(()) } else { Err(anyhow!("no se pudo escribir el PDF")) }
}
// ponytail: fuera de Windows se usa el diálogo de impresión, que también guarda en PDF.
#[cfg(not(windows))]
fn export_pdf(window: &WebviewWindow, _: &str) -> Result<Value> {
    window.print()?;
    Ok(Value::Null)
}

fn inbox_call(name: &str, mut a: Args) -> Result<Value> {
    if name == "inbox-state" && core::current().is_none() {
        return Ok(Value::Null);
    }
    let v = core::vault()?;
    match name {
        "inbox-state" => Ok(core::inbox_state(&v)),
        "inbox-set-config" => {
            inbox::set_config(&v, &a.raw(0))?;
            Ok(core::inbox_state(&v))
        }
        "inbox-propose" => core::inbox_ask(&v, a.str(0)?, "transcript"),
        "inbox-suggest" => core::inbox_ask(&v, a.str(0)?, "file"),
        "inbox-apply" => {
            let action = inbox::check_action(a.raw(2))?;
            ok(core::inbox_apply(&v, a.str(0)?, a.str(1)?, action)?)
        }
        "inbox-open-folder" => {
            let dir = v.abs(&inbox::config(&v).inbox)?;
            let opened = std::fs::create_dir_all(&dir).and_then(|()| open::that_detached(dir));
            opened.map(|()| Value::Null).map_err(|_| anyhow!(t("No se pudo abrir la carpeta de la bandeja")))
        }
        _ => bail!("canal desconocido: {name}"),
    }
}

// ── Versiones ────────────────────────────────────────────────────────────────────

fn git_call(name: &str, a: Args) -> Result<Value> {
    if name == "git-pending-push" && core::current().is_none() {
        return ok(0);
    }
    let root = core::root()?;
    let dir = &root;
    match name {
        "git-commit" => {
            let default = || format!("Snapshot {}", chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
            let oid = git::commit(dir, &a.opt(0).map_or_else(default, Into::into))?;
            if oid.is_some() {
                core::auto_push(dir);
            }
            ok(oid)
        }
        "git-graph" => {
            let pushed = settings::pushed(&core::key(dir));
            git::graph(dir, pushed.values().filter_map(|v| v.as_str().map(Into::into)).collect())
        }
        "git-checkout" => ok(git::checkout(dir, a.str(0)?)?),
        "git-changes" => ok(git::changes(dir)?),
        "git-pending-linestat" => git::pending_line_stat(dir),
        "git-pending-files" => ok(git::pending_files(dir)?),
        "git-create-branch" => ok(git::create_branch(dir, a.str(0)?, a.opt(1).unwrap_or_default())?),
        "git-merge-branch" => ok(git::merge_branch(dir)?),
        "git-delete-branch" => ok(git::delete_branch(dir, a.str(0)?)?),
        "git-commit-diff" => ok(git::commit_diff(dir, a.str(0)?)?),
        "git-add-tag" => ok(git::add_tag(dir, a.str(0)?, a.str(1)?)?),
        "git-remove-tag" => ok(git::remove_tag(dir, a.str(0)?)?),
        "git-note-history" => ok(git::note_history(dir, a.str(0)?)?),
        "git-note-versions" => ok(git::note_versions(dir, a.str(0)?)?),
        "git-cloud-origin" => ok(git::cloud_origin(dir, a.str(0)?, a.str(1)?)?),
        "git-read-note-at" => ok(git::read_at(dir, a.str(0)?, a.str(1)?).ok().flatten()),
        "git-tree-at" => ok(git::tree_at(dir, a.str(0)?)?),
        "git-restore-tree" => ok(git::restore_tree(dir, a.str(0)?)?),
        "git-changed-files" => ok(git::changed_files(dir, a.str(0)?)?),
        "git-pending-push" => {
            let pushed = settings::pushed(&core::key(dir));
            let since = git::current_branch(dir).and_then(|b| pushed.get(&b)?.as_str().map(String::from));
            ok(git::ahead_count(dir, since.as_deref()))
        }
        "git-push" => {
            let token = github_token()?;
            let remote = git::get_remote(dir)
                .ok_or_else(|| anyhow!(t("Este cuaderno todavía no tiene respaldo en la nube. Activalo primero.")))?;
            core::ensure_version(dir)?;
            let s = git::sync(dir, &github::normalize_remote(&remote), &token).map_err(backup_error)?;
            settings::set_pushed(&core::key(dir), &s.branch, &s.oid)?;
            ok(json!({"branch": s.branch, "oid": s.oid, "pulled": s.pulled, "cloudCopies": s.cloud_copies}))
        }
        _ => bail!("canal desconocido: {name}"),
    }
}

// ── GitHub y respaldo ─────────────────────────────────────────────────────────────

fn github_config() -> Value {
    let s = settings::load();
    json!({
        "connected": secret(Secret::Github).is_some(),
        "login": s["github"]["login"],
        "remote": core::current().and_then(|r| git::get_remote(&r)), // el de ESTE cuaderno
        "autoPush": s["github"]["autoPush"] == true,
    })
}
fn onboarding() -> Value {
    json!({"state": settings::load()["backup"]["onboarding"]})
}

fn cloud_call(name: &str, a: Args) -> Result<Value> {
    match name {
        "github-get-config" => {}
        "github-start-device-flow" => {
            let code = github::device_code().map_err(backup_error)?;
            let out = json!({"userCode": code.user, "verificationUri": code.url});
            open_url(&code.url);
            *lock(&state().device) = Some(code);
            return Ok(out);
        }
        "github-complete-device-flow" => {
            let code = lock(&state().device).take().ok_or_else(|| anyhow!(t("No hay un device flow en curso")))?;
            let connect = || -> Result<()> {
                let token = github::poll_token(&code)?;
                let login = github::login(&token)?;
                set_secret(Secret::Github, &token)?;
                settings::set("github", "login", login.into())
            };
            connect().map_err(backup_error)?;
        }
        "github-set-remote" => {
            if let Some(root) = core::current() {
                git::set_remote(&root, &github::normalize_remote(a.str(0)?))?;
            }
        }
        "github-set-auto-push" => settings::set("github", "autoPush", a.yes(0).into())?,
        "github-disconnect" => {
            set_secret(Secret::Github, "")?;
            settings::set("github", "login", Value::Null)?;
        }
        "github-list-repos" => return ok(github::list_repos(&github_token()?).map_err(backup_error)?),
        "vault-enable-backup" => {
            core::first_backup(&core::root()?)?;
            settings::set("github", "autoPush", true.into())?;
            settings::set("backup", "onboarding", "completado".into())?;
        }
        "vault-backup-other" => return ok(core::first_backup(&core::known(a.str(0)?)?)?),
        "backup-onboarding-get" => return Ok(onboarding()),
        "backup-onboarding-set" => {
            if let Some(s) = a.opt(0).filter(|s| ["invitado", "diferido", "completado"].contains(s)) {
                settings::set("backup", "onboarding", s.into())?;
            }
            return Ok(onboarding());
        }
        "backup-open-signup" => {
            open_url("https://github.com/signup");
            return Ok(Value::Null);
        }
        _ => bail!("canal desconocido: {name}"),
    }
    Ok(github_config())
}

/// Solo páginas web y correo: nunca un archivo ni otro programa.
pub fn open_url(url: &str) {
    if ["https://", "http://", "mailto:"].iter().any(|s| url.starts_with(s)) {
        let _ = open::that_detached(url);
    }
}

// ── Transcripción ────────────────────────────────────────────────────────────────

/// Lo usan los Ajustes de Geode y los de la barra de Eco.
pub fn asr_call(action: &str, value: Option<&str>) -> Result<()> {
    match action {
        "status" => {}
        "set-engine" => asr::set_engine(value.unwrap_or_default())?,
        "download" => asr::download(),
        "cancel" => asr::cancel(),
        "remove" => asr::remove()?,
        _ => bail!("canal desconocido: asr-{action}"),
    }
    Ok(())
}

// ── IA ───────────────────────────────────────────────────────────────────────────

fn ai_call(name: &str, mut a: Args) -> Result<Value> {
    let engine = |id: Option<&str>| id.and_then(Engine::parse);
    match name {
        "ai-get-config" => {}
        "ai-set-key" => set_secret(Secret::OpenRouter, a.str(0)?)?,
        "ai-clear-key" => set_secret(Secret::OpenRouter, "")?,
        "ai-set-model" => settings::set("ai", "model", a.raw(0))?,
        "ai-set-dictation-model" => settings::set("ai", "dictationModel", a.opt(0).filter(|m| !m.is_empty()).into())?,
        "ai-set-enabled" => settings::set("ai", "enabled", a.yes(0).into())?,
        "ai-set-engine" => settings::set("ai", "engine", engine(a.opt(0)).map(Engine::id).into())?, // sin valor = OpenRouter
        "ai-set-cli-model" => {
            let engine = engine(a.opt(0)).ok_or_else(|| anyhow!(t("Motor de IA desconocido")))?;
            let model = a.opt(1).unwrap_or_default().trim();
            if !model.is_empty() && !ai_cli::valid_model(model) {
                bail!(t("Ese nombre de modelo no es válido: usá solo letras, números, puntos y guiones."));
            }
            let model = Value::from(Some(model).filter(|m| !m.is_empty())); // nada = el del programa
            settings::update(|s| s["ai"]["cliModels"][engine.id()] = model)?;
        }
        "ai-list-models" => return ok(ai::list_models(secret(Secret::OpenRouter).as_deref())?),
        "ai-usage" => return ok(secret(Secret::OpenRouter).map(|k| ai::usage(&k)).transpose()?),
        "ai-detect-clis" => return ok(ai_cli::detect()),
        "ai-transcribe" => return ok(ai::transcribe(a.opt(0).unwrap_or_default())?),
        "ai-suggest-message" | "ai-suggest-version" => {
            let provider = Provider::current()?;
            let diff = git::pending_diff(&core::root()?)?;
            let human = |e| provider.error(e, None);
            if name == "ai-suggest-message" {
                return ok(if diff.is_empty() { String::new() } else { provider.message(&diff).map_err(human)? });
            }
            let empty = || Ok(Default::default());
            let (title, body) = if diff.is_empty() { empty() } else { provider.version(&diff, &Stop::after(120)).map_err(human) }?;
            return ok(json!({"title": title, "description": body}));
        }
        "ai-generate-text" => {
            let provider = Provider::current()?;
            let written = provider.write(a.str(0)?, a.opt(1).unwrap_or_default(), a.opt(2).unwrap_or_default());
            return ok(written.map_err(|e| provider.error(e, None))?);
        }
        "ai-test-engine" => {
            if let Some(engine) = engine(a.opt(0)) {
                let model = settings::load()["ai"]["cliModels"][engine.id()].as_str().map(String::from);
                return Ok(ai_cli::test(engine, model.as_deref()));
            }
            let model = settings::load()["ai"]["model"].as_str().map(String::from);
            let (Some(key), Some(model)) = (secret(Secret::OpenRouter), model) else {
                return ok(json!({"ok": false, "message": t("Guardá una API key y elegí un modelo para probar OpenRouter.")}));
            };
            let provider = Provider::OpenRouter { key, model };
            return Ok(match provider.write("Respondé solo: OK", "OK", "") {
                Ok(_) => json!({"ok": true, "message": t("OpenRouter respondió con tu API key.")}),
                Err(e) => json!({"ok": false, "message": provider.error(e, None).to_string()}),
            });
        }
        "ai-agent-ask" => return ask_agent(a.raw(0), a.opt(1), a.str(2)?),
        "ai-sessions-list" => return ok(core::current().map(|r| sessions::list(&r)).unwrap_or_default()),
        "ai-session-read" => return ok(sessions::read(&core::root()?, a.str(0)?)?),
        "ai-session-delete" => return ok(change_session(sessions::delete, a.str(0)?)?),
        "ai-session-restore" => return ok(change_session(sessions::restore, a.str(0)?)?),
        "ai-sessions-cloud-get" => return ok(core::current().map(|r| sessions::cloud(&r))),
        "ai-sessions-cloud-set" => return ok(share_sessions(a.yes(0))?),
        "ai-agent-cancel" => {
            if let Some(stop) = &*lock(&state().agent) {
                stop.cancelled.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            return Ok(Value::Null);
        }
        _ => bail!("canal desconocido: {name}"),
    }
    Ok(ai::config())
}

/// Conversación que llega de la ventana, validada y acotada a los últimos turnos.
fn agent_turns(raw: Value) -> Result<Vec<Turn>> {
    let one = |m: &Value| serde_json::from_value::<Turn>(m.clone()).ok();
    let valid = |m: &Turn| ["user", "assistant"].contains(&m.role.as_str()) && !m.text.trim().is_empty();
    let turns: Vec<Turn> = raw.as_array().into_iter().flatten().filter_map(one).filter(valid).collect();
    if turns.last().is_none_or(|m| m.role != "user") {
        bail!(t("Escribí qué necesitás"));
    }
    Ok(turns[turns.len().saturating_sub(11)..].to_vec())
}
fn change_session(change: fn(&Path, &str) -> Result<()>, id: &str) -> Result<()> {
    let root = core::root()?;
    change(&root, id)?;
    if sessions::cloud(&root) {
        core::push_later(root);
    }
    Ok(())
}
/// Si las conversaciones de este cuaderno van a GitHub. Al activarlo se suben ya, para que
/// un problema se vea en el momento.
fn share_sessions(on: bool) -> Result<()> {
    let root = core::root()?;
    sessions::set_cloud(&root, on)?;
    // Sin notas en la nube todavía, van con el primer respaldo.
    let started = !settings::pushed(&core::key(&root)).is_empty();
    if let (true, true, Some(remote), Some(token)) = (on, started, git::get_remote(&root), secret(Secret::Github)) {
        sessions::sync(&root, &github::normalize_remote(&remote), &token).map_err(backup_error)?;
    }
    Ok(())
}
fn ask_agent(turns: Value, active: Option<&str>, session: &str) -> Result<Value> {
    let stop = Stop::after(60 * 60);
    {
        let mut slot = lock(&state().agent);
        if slot.is_some() {
            bail!(t("El agente todavía está trabajando en el pedido anterior."));
        }
        *slot = Some(stop.clone());
    }
    // Pase lo que pase, al terminar se puede volver a preguntar.
    struct Free;
    impl Drop for Free {
        fn drop(&mut self) {
            *lock(&state().agent) = None;
        }
    }
    let _free = Free;
    let (root, turns, provider) = (core::root()?, agent_turns(turns)?, Provider::current()?);
    let converse = |system: &str, talk: &[Turn]| {
        provider.converse(system, talk, &Stop { cancelled: stop.cancelled.clone(), ..Stop::after(300) })
    };
    let question = turns.last().map(|m| m.text.clone()).unwrap_or_default();
    sessions::begin(&root, session, &question)?;
    let steps = std::cell::RefCell::new(vec![]);
    let on_step = |step: Value| {
        steps.borrow_mut().push(step.clone());
        emit("geode:ai-agent-step", step);
    };
    let out = agent::run(&root, turns, active, session, converse, on_step, &stop);
    let done = sessions::Exchange {
        question,
        steps: steps.take(),
        answer: out.as_ref().ok().filter(|a| !a.is_empty()).cloned(),
        failed: !stop.is_cancelled() && out.as_ref().map_or(true, String::is_empty),
    };
    // La respuesta ya está: que falle guardarla no la descarta.
    if let Err(e) = sessions::finish(&root, session, done) {
        eprintln!("[agente] no se pudo guardar la conversación: {e}");
    }
    if sessions::cloud(&root) {
        core::push_later(root.clone());
    }
    match out {
        Ok(answer) if answer.is_empty() => ok(t("No llegué a una respuesta. Probá con un pedido más concreto.")),
        Ok(answer) => ok(answer),
        Err(_) if stop.is_cancelled() => Ok(Value::Null),
        Err(e) => {
            eprintln!("[agente] falló el pedido: {e}");
            Err(provider.error(e, Some(t("El agente no pudo responder. Revisá el modelo y el saldo en Ajustes → IA y probá de nuevo."))))
        }
    }
}

/// Abre lo último que se usó. Si la carpeta ya no está, se arranca sin cuaderno.
pub fn restore() {
    if let Some(last) = settings::load()["lastVault"].as_str() {
        let _ = core::open(Path::new(last));
    }
}
