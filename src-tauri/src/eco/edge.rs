//! La ventana de Eco: una franja transparente contra un borde de la pantalla, siempre encima.
//! Deja pasar los clics salvo donde la interfaz dibuja algo, así nunca tapa lo que hay debajo.

use super::Eco;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewWindow};

/// Ancho de la franja en píxeles lógicos: la barra, el panel y sus sombras.
const WIDTH: f64 = 472.;

/// Dónde está Eco dentro de su ventana, en píxeles lógicos. Lo informa la interfaz.
#[derive(Default, Deserialize)]
pub struct Zone {
    /// `[x, y, ancho, alto]`
    rects: Vec<[f64; 4]>,
    /// Con la barra escondida solo se vigila el borde: los clics siguen de largo.
    open: bool,
}

impl Zone {
    fn contains(&self, x: f64, y: f64) -> bool {
        self.rects.iter().any(|[l, t, w, h]| x >= *l && x < l + w && y >= *t && y < t + h)
    }
}

#[derive(Clone, Serialize)]
struct Mouse {
    inside: bool,
}

/// Mantiene la ventana en su borde y avisa cuando el mouse entra o sale.
pub fn run(app: AppHandle) {
    let Some(window) = app.get_webview_window("eco") else { return };
    let mut placed = None;
    let mut was_inside = false;
    let mut hidden = false;
    for tick in 0u32.. {
        // Cada segundo: pudo cambiar la resolución, la barra de tareas o el borde elegido.
        if tick % 25 == 0 {
            place(&app, &window, &mut placed);
            // Un juego, un video o una presentación: ni la línea, salvo que haya algo abierto.
            let hide = !app.state::<Eco>().zone.lock().unwrap().open && fullscreen();
            if hide != hidden {
                hidden = hide;
                set_visible(&window, !hide);
            }
        }
        if let (Some((at, _, scale)), Ok(mouse)) = (placed, app.cursor_position()) {
            let eco = app.state::<Eco>();
            let zone = eco.zone.lock().unwrap();
            let (x, y) = ((mouse.x - at.x as f64) / scale, (mouse.y - at.y as f64) / scale);
            let pressed = button_pressed();
            // Arrastrar una barra de desplazamiento contra el borde no abre Eco.
            let inside = zone.contains(x, y) && (zone.open || !(pressed || hidden));
            let pass = !(zone.open && inside);
            drop(zone);
            // A mitad de un arrastre no se cambia: seleccionar texto puede salirse del panel.
            if !pressed {
                click_through(&window, pass);
            }
            if inside != was_inside {
                was_inside = inside;
                let _ = app.emit("mouse", Mouse { inside });
            }
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

type Place = (PhysicalPosition<i32>, PhysicalSize<u32>, f64);

fn place(app: &AppHandle, window: &WebviewWindow, placed: &mut Option<Place>) {
    let Ok(Some(monitor)) = app.primary_monitor() else { return };
    let left = app.state::<Eco>().settings.lock().unwrap().left_edge;
    let area = monitor.work_area();
    let scale = monitor.scale_factor();
    let size = PhysicalSize::new((WIDTH * scale) as u32, area.size.height);
    let x = if left { area.position.x } else { area.position.x + area.size.width as i32 - size.width as i32 };
    let next = (PhysicalPosition::new(x, area.position.y), size, scale);
    if *placed != Some(next) && window.set_position(next.0).and_then(|()| window.set_size(size)).is_ok() {
        *placed = Some(next);
    }
}

#[cfg(windows)]
fn button_pressed() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
    // El bit más alto (el signo) dice si está apretado ahora.
    unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0 || GetAsyncKeyState(VK_RBUTTON.0 as i32) < 0 }
}

#[cfg(windows)]
fn fullscreen() -> bool {
    use windows::Win32::UI::Shell::*;
    let state = unsafe { SHQueryUserNotificationState() };
    state.is_ok_and(|s| [QUNS_BUSY, QUNS_RUNNING_D3D_FULL_SCREEN, QUNS_PRESENTATION_MODE].contains(&s))
}

/// A mano y no con `show`, que le saca el foco a la aplicación en uso.
#[cfg(windows)]
pub fn set_visible(window: &WebviewWindow, visible: bool) {
    use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::*};
    let Ok(hwnd) = window.hwnd() else { return };
    let _ = unsafe { ShowWindowAsync(HWND(hwnd.0), if visible { SW_SHOWNOACTIVATE } else { SW_HIDE }) };
}

/// A mano y no con `set_ignore_cursor_events`: Tauri reescribe todos los estilos y se perdería
/// WS_EX_TOOLWINDOW, que saca a Eco de Alt+Tab.
#[cfg(windows)]
pub fn click_through(window: &WebviewWindow, on: bool) {
    use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::*};
    let Ok(hwnd) = window.hwnd() else { return };
    let hwnd = HWND(hwnd.0);
    let pass = (WS_EX_TRANSPARENT | WS_EX_LAYERED).0 as isize;
    unsafe {
        // Se mira el estilo real en cada vuelta: Tauri puede haberlo reescrito.
        let before = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let style = before & !(WS_EX_APPWINDOW.0 as isize) | WS_EX_TOOLWINDOW.0 as isize;
        let style = if on { style | pass } else { style & !pass };
        if style != before {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style);
        }
    }
}

#[cfg(not(windows))]
fn button_pressed() -> bool {
    false
}
#[cfg(not(windows))]
fn fullscreen() -> bool {
    false
}
#[cfg(not(windows))]
pub fn set_visible(_: &WebviewWindow, _: bool) {}
#[cfg(not(windows))]
pub fn click_through(window: &WebviewWindow, on: bool) {
    let _ = window.set_ignore_cursor_events(on);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zone_covers_only_its_rects() {
        let zone = Zone { rects: vec![[400., 100., 72., 200.], [10., 0., 50., 50.]], open: true };
        assert!(zone.contains(400., 100.) && zone.contains(471.9, 299.) && zone.contains(20., 20.));
        assert!(!zone.contains(472., 150.) && !zone.contains(399., 150.) && !zone.contains(20., 50.));
        assert!(!Zone::default().contains(0., 0.));
    }
}
