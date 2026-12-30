#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agent;
mod ai;
mod ai_cli;
mod attachments;
mod core;
mod asr;
mod dictation;
mod drafts;
mod eco;
mod fsx;
mod git;
mod github;
mod i18n;
mod inbox;
mod ipc;
mod links;
mod mcp;
mod meaning;
mod net;
mod obsidian;
mod plugins;
mod protocols;
mod search;
mod sessions;
mod settings;
mod shortcuts;
mod spell;
mod updates;
mod vault;
#[cfg(test)]
mod vault_tests;

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::webview::{NewWindowResponse, PermissionKind, PermissionResponse};
use tauri::{AppHandle, Manager, WebviewWindowBuilder, WindowEvent};

pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show().and_then(|()| w.unminimize()).and_then(|()| w.set_focus());
    }
}

/// Lo que hay que hacer antes de cerrar o de actualizar: nada de lo escrito queda sin guardar.
pub fn wind_down(app: &AppHandle) {
    eco::finish(app);
    std::thread::sleep(Duration::from_millis(700)); // el autoguardado espera 600 ms
    // La versión de cierre y su respaldo, sin dejar la app colgada si no hay red.
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        if let Some(root) = core::snapshot(false) {
            core::auto_push(&root);
        }
        let _ = tx.send(());
    });
    let _ = rx.recv_timeout(Duration::from_secs(3));
}

/// Salir de verdad (desde la bandeja).
fn quit(app: &AppHandle) {
    for w in app.webview_windows().values() {
        let _ = w.hide();
    }
    let app = app.clone();
    std::thread::spawn(move || {
        wind_down(&app);
        app.exit(0);
    });
}

fn setup(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let handle = app.handle().clone();
    // Otra carpeta de datos, para probar sin tocar la de siempre.
    settings::init(match std::env::var_os("GEODE_DIR") {
        Some(dir) => dir.into(),
        None => app.path().app_data_dir()?,
    });
    std::fs::create_dir_all(settings::dir())?;
    // Solo en la carpeta de siempre: una de prueba no tiene por qué abrir los cuadernos de verdad.
    if std::env::var_os("GEODE_DIR").is_none()
        && let Err(e) = settings::import_electron(&app.path().data_dir()?.join("geode"))
    {
        eprintln!("[ajustes] no se pudieron traer los de la versión anterior: {e}");
    }
    let _ = core::APP.set(handle.clone());
    i18n::set_pref(settings::load()["language"].as_str().unwrap_or("system"));
    ipc::restore();
    eco::setup(&handle)?;

    for config in &app.config().app.windows {
        let builder = WebviewWindowBuilder::from_config(&handle, config)?;
        let window = match config.label.as_str() {
            // Los enlaces se abren en el navegador del sistema, y la ventana nunca navega afuera.
            "main" => builder
                .title(eco::NAME)
                .on_new_window(|url, _| {
                    ipc::open_url(url.as_str());
                    NewWindowResponse::Deny
                })
                .on_navigation(|url| {
                    let ours = matches!(url.host_str(), Some("tauri.localhost" | "localhost")) || url.scheme() == "tauri";
                    if !ours {
                        ipc::open_url(url.as_str());
                    }
                    ours
                })
                .build()?,
            _ => builder.build()?,
        };
        match window.label() {
            "dictado" => eco::edge::click_through(&window, true),
            // Recién con la ventana creada: es la que pega al borde. Mientras, que no tape clics.
            "eco" => {
                eco::edge::click_through(&window, true);
                let handle = handle.clone();
                std::thread::spawn(move || eco::edge::run(handle));
            }
            _ => {}
        }
    }

    let item = |id, text: &str| MenuItem::with_id(app, id, i18n::t(text), true, None::<&str>);
    let (open, note, bar, exit) =
        (item("open", "Abrir Geode")?, item("note", "Nota rápida")?, item("bar", "Mostrar la barra")?, item("quit", "Salir")?);
    let line = PredefinedMenuItem::separator(app)?;
    TrayIconBuilder::with_id("main")
        .icon(app.default_window_icon().ok_or("falta el icono")?.clone())
        .tooltip(eco::NAME)
        .menu(&Menu::with_items(app, &[&open, &note, &bar, &line, &exit])?)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id().as_ref() {
            "note" => eco::show(app, "quick-note"),
            "bar" => eco::show(app, "open"),
            "quit" => quit(app),
            _ => show_main(app),
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                show_main(tray.app_handle());
            }
        })
        .build(app)?;

    if !dictation::register(&handle, &shortcuts::current("dictation")) {
        eprintln!("[dictado] el atajo lo usa otra aplicación");
    }
    std::thread::spawn(core::watch);
    std::thread::spawn(meaning::watch);
    std::thread::spawn(move || updates::watch(handle));
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "mcp") {
        let root = args.iter().position(|a| a == "--vault").and_then(|i| args.get(i + 1));
        let served = match root {
            Some(root) => mcp::serve(Path::new(root)),
            None => Err(anyhow::anyhow!("Uso: geode mcp --vault <carpeta>")),
        };
        if let Err(e) = served {
            eprintln!("[mcp] {e}");
            std::process::exit(1);
        }
        return;
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _| {
            // Para las pruebas: lo mismo que «Salir» en la bandeja.
            if cfg!(debug_assertions) && args.iter().any(|a| a == "--salir") { quit(app) } else { show_main(app) }
        }))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .register_asynchronous_uri_scheme_protocol("geode-vault", |ctx, request, responder| {
            let allowed = ctx.webview_label() == "main";
            tauri::async_runtime::spawn_blocking(move || {
                responder.respond(if allowed { protocols::vault(&request) } else { protocols::missing() });
            });
        })
        .register_uri_scheme_protocol("geode-plugin", |_, request| protocols::plugin(&request))
        // El dictado usa el micrófono; nada más se concede.
        .on_permission_request(|webview, kind| match kind {
            PermissionKind::Microphone if webview.label() == "main" => PermissionResponse::Allow,
            PermissionKind::ClipboardRead => PermissionResponse::Default,
            _ => PermissionResponse::Deny,
        })
        .invoke_handler(tauri::generate_handler![
            ipc::ipc, eco::get_state, eco::list_apps, eco::list_installed, eco::app_icon, eco::start, eco::stop,
            eco::mute_mic, eco::list_sessions, eco::get_session, eco::delete_session, eco::export_session,
            eco::open_file, eco::choose_folder, eco::save_settings, eco::set_key, eco::asr, eco::set_zone, eco::quick_note,
            eco::open_geode
        ])
        .setup(setup)
        // Cerrar esconde: la app sigue en la bandeja del sistema. Se sale desde ahí.
        .on_window_event(|window, event| {
            if let (WindowEvent::Resized(_), "main") = (event, window.label()) {
                static MAXIMIZED: AtomicBool = AtomicBool::new(false);
                let now = window.is_maximized().unwrap_or(false);
                if MAXIMIZED.swap(now, Relaxed) != now {
                    core::emit("geode:window-maximize-changed", now); // cambia el icono del botón
                }
            }
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                if window.label() == "main" {
                    let _ = window.hide();
                    std::thread::spawn(|| {
                        std::thread::sleep(Duration::from_millis(700)); // que llegue lo último que se escribió
                        core::snapshot_and_push(false);
                    });
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("no se pudo iniciar Geode");
}
