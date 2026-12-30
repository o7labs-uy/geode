//! Dictado con un atajo que anda aunque Geode no esté al frente. Acá se escucha el atajo y se
//! muestra la ventanita; grabar y transcribir lo hace la ventana principal. El atajo no
//! avisa cuándo se suelta: se aprieta para empezar y se aprieta para terminar.

use crate::core::emit;
use crate::eco::edge;
use crate::i18n::{t, tf};
use crate::shortcuts;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Manager, PhysicalPosition};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

static RECORDING: AtomicBool = AtomicBool::new(false);
/// El atajo que está registrado ahora.
static ACTIVE: Mutex<Option<String>> = Mutex::new(None);

pub fn registered() -> bool {
    ACTIVE.lock().unwrap().is_some()
}

fn pressed(app: &AppHandle) {
    let focused = app.get_webview_window("main").is_some_and(|w| w.is_focused().unwrap_or(false));
    emit("geode:dictation-command", json!({
        "action": if RECORDING.load(Relaxed) { "stop" } else { "start" },
        "target": if focused { "cursor" } else { "daily" }, // si no estaba al frente, a la nota de hoy
    }));
}
fn try_register(app: &AppHandle, accel: &str) -> bool {
    // El nombre de la tecla «+» que entiende el sistema.
    let native = accel.replace("+Plus", "+=");
    app.global_shortcut()
        .on_shortcut(native.as_str(), |app, _, e| if e.state == ShortcutState::Pressed { pressed(app) })
        .is_ok()
}
/// Cambia el atajo. Si el sistema no deja (lo usa otra app), queda el anterior.
pub fn register(app: &AppHandle, accel: &str) -> bool {
    let mut active = ACTIVE.lock().unwrap();
    if active.as_deref() == Some(accel) {
        return true;
    }
    if !try_register(app, accel) {
        return false;
    }
    if let Some(old) = active.replace(accel.into()) {
        let _ = app.global_shortcut().unregister(old.replace("+Plus", "+=").as_str());
    }
    true
}

/// La ventana cuenta en qué etapa está; la ventanita lo muestra.
pub fn status(app: &AppHandle, status: Value) {
    let state = status["state"].as_str().unwrap_or_default();
    RECORDING.store(state == "listening", Relaxed);
    let (default, hide_ms) = match state {
        "listening" => ("Escuchando…", 0),
        "transcribing" => ("Transcribiendo…", 0),
        "done" => ("Listo", 2200),
        "error" => ("No se pudo dictar", 4500),
        _ => ("", 1),
    };
    let text = status["message"].as_str().filter(|m| !m.is_empty()).map_or_else(|| t(default), Into::into);
    let sub = if state == "listening" {
        tf("{shortcut} para terminar", &[("shortcut", &shortcuts::label(&shortcuts::current("dictation")))])
    } else {
        String::new()
    };
    let Some(w) = app.get_webview_window("dictado") else { return };
    static TURN: AtomicU32 = AtomicU32::new(0);
    let turn = TURN.fetch_add(1, Relaxed) + 1;
    if !default.is_empty() {
        let mouse = app.cursor_position().ok();
        let monitor = mouse.and_then(|m| app.monitor_from_point(m.x, m.y).ok().flatten()).or(app.primary_monitor().ok().flatten());
        if let (Some(m), Ok(size)) = (monitor, w.outer_size()) {
            let area = m.work_area();
            let x = area.position.x + (area.size.width as i32 - size.width as i32) / 2;
            let y = area.position.y + area.size.height as i32 - size.height as i32 - (40. * m.scale_factor()) as i32;
            let _ = w.set_position(PhysicalPosition::new(x, y));
        }
        let _ = w.eval(format!("set({}, {}, {})", json!(state), json!(text), json!(sub)));
        edge::set_visible(&w, true); // sin sacarle el foco a la app en uso
    }
    if hide_ms > 0 {
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(hide_ms));
            if TURN.load(Relaxed) == turn {
                edge::set_visible(&w, false);
            }
        });
    }
}
