//! Captura de audio: micrófono, una aplicación puntual o todo el equipo.
//! Todo sale en el formato nativo del ASR: PCM 16 bits, 16 kHz, mono.
//! Para portar a otro sistema alcanza con otro `mod platform` con las mismas funciones.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering::Relaxed},
};
use std::time::Duration;

pub const RATE: usize = 16_000;
pub const BYTES_PER_SEC: usize = RATE * 2;
pub type Tx = tokio::sync::mpsc::UnboundedSender<Vec<u8>>;

/// Una aplicación que tiene audio abierto en este momento.
#[derive(Clone, Debug, serde::Serialize)]
pub struct AppAudio {
    pub name: String,
    /// Proceso raíz (en navegadores y Teams el audio sale de un hijo).
    pub pid: u32,
    pub playing: bool,
    pub mic: bool,
}

/// Una aplicación instalada, esté abierta o no.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Installed {
    /// Ejecutable, igual que `AppAudio::name`.
    pub name: String,
    pub label: String,
    /// Identificador en la carpeta de aplicaciones de Windows; de ahí sale el icono.
    #[serde(default)]
    pub id: String,
}

#[derive(Clone, Copy, Debug)]
pub enum Source {
    Mic,
    App(u32),
    /// Todo lo que suena en el equipo, menos esta app.
    System,
}

pub use platform::{active_apps, icon, installed_apps, pid_alive, running_path};

/// Captura hasta que `stop` sea true. Si el dispositivo falla o cambia, reabre.
/// Al terminar suelta `tx`, y eso es lo que le avisa al ASR que cierre.
pub fn spawn(
    source: Source,
    stop: Arc<AtomicBool>,
    muted: Arc<AtomicBool>,
    tx: Tx,
    on_error: impl Fn(String) + Send + 'static,
) {
    std::thread::spawn(move || {
        let mut reported = false;
        let mut output = None;
        while !stop.load(Relaxed) && !tx.is_closed() {
            if let Err(e) = platform::capture(source, &mut output, &stop, &muted, &tx) {
                output = None;
                if !reported {
                    on_error(format!("{source:?}: {e}"));
                    reported = true;
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        }
    });
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::collections::{HashMap, VecDeque};
    use std::time::Instant;
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    use wasapi::*;

    fn processes() -> anyhow::Result<System> {
        let mut sys = System::new()?;
        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
        Ok(sys)
    }

    pub fn pid_alive(pid: u32) -> bool {
        let Ok(mut sys) = System::new() else {
            return true;
        };
        let pid = Pid::from_u32(pid);
        sys.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid]),
            true,
            ProcessRefreshKind::nothing(),
        );
        sys.process(pid).is_some()
    }

    /// Las aplicaciones del menú Inicio, incluidas las de Microsoft Store. Deja afuera
    /// las de Windows y, si varios accesos abren el mismo ejecutable, queda el de nombre más corto.
    // ponytail: PowerShell en vez de COM a mano (IShellItem2); tarda un segundo y se pide solo al abrir Ajustes.
    const INSTALLED: &str = r"
$ErrorActionPreference = 'SilentlyContinue'
[Console]::OutputEncoding = New-Object Text.UTF8Encoding $false
$apps = foreach ($i in (New-Object -ComObject Shell.Application).NameSpace('shell:AppsFolder').Items()) {
  $exe = $i.ExtendedProperty('System.Link.TargetParsingPath')
  $dir = $i.ExtendedProperty('System.AppUserModel.PackageInstallPath')
  if ($dir) {
    $id = ($i.Path -split '!')[1]
    $xml = [xml](Get-Content -LiteralPath (Join-Path $dir 'AppxManifest.xml') -Raw -Encoding UTF8)
    $one = $xml.Package.Applications.Application | Where-Object { $_.Id -eq $id } | Select-Object -First 1
    $exe = if ($one.Executable) { Join-Path $dir $one.Executable }
  } elseif ($i.ExtendedProperty('System.Link.Arguments') -match '--processStart[ =]+(\S+\.exe)') {
    $exe = Join-Path (Split-Path $exe) $Matches[1]
  }
  if ($exe -like '*.exe' -and $exe -notlike ($env:windir + '\*')) {
    [pscustomobject]@{ name = Split-Path $exe -Leaf; label = $i.Name; id = $i.Path }
  }
}
$apps = $apps | Group-Object name | ForEach-Object { $_.Group | Sort-Object { $_.label.Length } | Select-Object -First 1 }
ConvertTo-Json -Compress @($apps | Sort-Object label)
";

    pub fn installed_apps() -> anyhow::Result<Vec<Installed>> {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", INSTALLED])
            .creation_flags(CREATE_NO_WINDOW)
            .output()?;
        serde_json::from_slice(&out.stdout).map_err(|e| {
            let stderr = String::from_utf8_lossy(&out.stderr);
            anyhow::anyhow!("no se pudieron listar las aplicaciones instaladas: {e} {stderr}")
        })
    }

    /// Sube por los padres mientras el ejecutable sea el mismo. WebView2 es de la aplicación
    /// que lo abrió: WhatsApp y Teams suenan desde ahí.
    fn root(sys: &System, pid: u32) -> Option<(u32, String)> {
        let mut p = sys.process(Pid::from_u32(pid))?;
        while let Some(parent) = p.parent().and_then(|id| sys.process(id)) {
            // start_time: Windows recicla PIDs, un "padre" más nuevo no es el padre.
            let same = parent.name() == p.name() || p.name() == "msedgewebview2.exe";
            if !same || parent.start_time() > p.start_time() {
                break;
            }
            p = parent;
        }
        Some((p.pid().as_u32(), p.name().to_string_lossy().into_owned()))
    }

    /// Dónde está el ejecutable de una aplicación abierta.
    pub fn running_path(name: &str) -> Option<String> {
        let mut sys = processes().ok()?;
        let is_it = |p: &&sysinfo::Process| p.name().eq_ignore_ascii_case(name);
        let pid = sys.processes().values().find(is_it)?.pid();
        let exe = ProcessRefreshKind::nothing().with_exe(sysinfo::UpdateKind::Always);
        sys.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), false, exe);
        Some(sys.process(pid)?.exe()?.to_string_lossy().into_owned())
    }

    /// El icono que muestra Windows para un ejecutable o un `shell:AppsFolder\\…`, en PNG.
    pub fn icon(source: &str) -> anyhow::Result<Vec<u8>> {
        use windows::Win32::{Foundation::SIZE, Graphics::Gdi::*, UI::Shell::*};
        use windows::core::HSTRING;
        const SIDE: i32 = 48;
        let _com = windows_core::init_mta()?;
        let mut pixels = vec![0u8; (SIDE * SIDE * 4) as usize];
        // SAFETY: `pixels` mide justo lo que GetDIBits escribe con este encabezado, y el
        // bitmap y el DC se liberan una sola vez, después de usarlos.
        let copied = unsafe {
            let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(source), None)?;
            let bitmap = item.GetImage(SIZE { cx: SIDE, cy: SIDE }, SIIGBF_ICONONLY)?;
            let mut info = BITMAPINFO::default();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = SIDE;
            info.bmiHeader.biHeight = -SIDE; // de arriba hacia abajo
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            let dc = GetDC(None);
            let out = Some(pixels.as_mut_ptr().cast());
            let copied = GetDIBits(dc, bitmap, 0, SIDE as u32, out, &mut info, DIB_RGB_COLORS);
            ReleaseDC(None, dc);
            let _ = DeleteObject(bitmap.into());
            copied
        };
        anyhow::ensure!(copied == SIDE, "Windows no devolvió el icono");
        // Llega en BGRA con el color ya multiplicado por la transparencia; PNG usa RGBA sin multiplicar.
        for p in pixels.chunks_exact_mut(4) {
            let a = p[3] as u32;
            let plain = |c: u8| if a == 0 { 0 } else { (c as u32 * 255 / a).min(255) as u8 };
            (p[0], p[1], p[2]) = (plain(p[2]), plain(p[1]), plain(p[0]));
        }
        anyhow::ensure!(pixels.iter().any(|b| *b != 0), "el icono está vacío");
        let mut out = vec![];
        let mut encoder = png::Encoder::new(&mut out, SIDE as u32, SIDE as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.write_header()?.write_image_data(&pixels)?;
        Ok(out)
    }

    pub fn active_apps() -> anyhow::Result<Vec<AppAudio>> {
        let _com = windows_core::init_mta()?;
        let devices = DeviceEnumerator::new()?;
        let sys = processes()?;
        let me = std::process::id();
        let mut apps: HashMap<u32, AppAudio> = HashMap::new();
        for direction in [Direction::Render, Direction::Capture] {
            for device in &devices.get_device_collection(direction)? {
                // Un dispositivo que se desconecta justo ahora no invalida al resto.
                let Ok(sessions) = device
                    .and_then(|d| d.get_iaudiosessionmanager())
                    .and_then(|m| m.get_audiosessionenumerator())
                else {
                    continue;
                };
                for session in (&sessions).into_iter().flatten() {
                    let (Ok(state), Ok(pid)) = (session.get_state(), session.get_process_id())
                    else {
                        continue;
                    };
                    if pid == 0 || state == SessionState::Expired {
                        continue;
                    }
                    let Some((pid, name)) = root(&sys, pid) else {
                        continue;
                    };
                    // svchost: servicios de Windows, no una aplicación que alguien quiera escuchar.
                    if pid == me || name.eq_ignore_ascii_case("svchost.exe") {
                        continue;
                    }
                    let active = state == SessionState::Active;
                    let app = apps.entry(pid).or_insert(AppAudio {
                        name,
                        pid,
                        playing: false,
                        mic: false,
                    });
                    match direction {
                        Direction::Render => app.playing |= active,
                        Direction::Capture => app.mic |= active,
                    }
                }
            }
        }
        let mut apps: Vec<_> = apps.into_values().collect();
        apps.sort_by_key(|a| (!a.mic, !a.playing, a.name.to_lowercase()));
        Ok(apps)
    }

    /// La salida por la que está sonando la fuente ahora mismo, según el medidor de Windows.
    fn sounding_output(source: Source) -> anyhow::Result<Option<String>> {
        let me = std::process::id();
        let mut sys = None;
        for device in &DeviceEnumerator::new()?.get_device_collection(Direction::Render)? {
            let Ok(device) = device else { continue };
            let Ok(sessions) =
                device.get_iaudiosessionmanager().and_then(|m| m.get_audiosessionenumerator())
            else {
                continue;
            };
            for session in (&sessions).into_iter().flatten() {
                let peak = session.get_audiometerinformation().and_then(|m| m.get_peak_value());
                if !peak.is_ok_and(|p| p > 0.001) {
                    continue;
                }
                let Ok(pid) = session.get_process_id() else { continue };
                let ours = match source {
                    Source::Mic => false,
                    Source::System => pid != me,
                    Source::App(app) => {
                        if sys.is_none() {
                            sys = Some(processes()?);
                        }
                        pid == app || sys.as_ref().and_then(|s| root(s, pid)).is_some_and(|r| r.0 == app)
                    }
                };
                if ours {
                    return Ok(Some(device.get_id()?));
                }
            }
        }
        Ok(None)
    }

    /// Windows deja afuera de la captura por aplicación el audio de llamadas (categoría
    /// «comunicaciones»: WhatsApp, por ejemplo) y entrega silencio sin avisar. Si la fuente está
    /// sonando y acá no llega nada, se vuelve con `output` apuntando a la salida por la que
    /// suena, para grabarla directamente.
    // ponytail: al grabar una salida entra todo lo que suene por ella, no solo la llamada, y con
    // `System` una llamada tapada por música en otra salida no se detecta; haría falta mezclar salidas.
    pub fn capture(
        source: Source,
        output: &mut Option<String>,
        stop: &AtomicBool,
        muted: &AtomicBool,
        tx: &Tx,
    ) -> anyhow::Result<()> {
        let _com = windows_core::init_mta()?;
        let mut client = match source {
            _ if output.is_some() => DeviceEnumerator::new()?
                .get_device(output.as_deref().unwrap_or_default())?
                .get_iaudioclient()?,
            Source::Mic => DeviceEnumerator::new()?
                .get_default_device(Direction::Capture)?
                .get_iaudioclient()?,
            Source::App(pid) => AudioClient::new_application_loopback_client(pid, true).join()?,
            // include_tree = false invierte el filtro: todo menos este proceso.
            Source::System => {
                AudioClient::new_application_loopback_client(std::process::id(), false).join()?
            }
        };
        client.initialize_client(
            &WaveFormat::new(16, 16, SampleType::Int, RATE, 1, None),
            Direction::Capture,
            StreamMode::EventsShared {
                autoconvert: true,
                buffer_duration_hns: 2_000_000,
            },
            None,
        )?;
        let event = client.set_get_eventhandle()?;
        let reader = client.get_audiocaptureclient()?;
        client.start_stream()?;
        let mut queue = VecDeque::new();
        let (mut last_loud, mut last_check, mut missed) = (Instant::now(), Instant::now(), 0);
        while !stop.load(Relaxed) {
            // Sin audio no hay eventos: el timeout es normal, solo sirve para mirar `stop`.
            let _ = event.wait_for_event(200);
            while reader.get_next_packet_size()?.unwrap_or(0) > 0 {
                reader.read_from_device_to_deque(&mut queue)?;
            }
            let chunk: Vec<u8> = queue.drain(..).collect();
            // Windows agrega ruido de ±1 al silencio.
            if chunk.chunks_exact(2).any(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs() > 2) {
                (last_loud, missed) = (Instant::now(), 0);
            }
            if !matches!(source, Source::Mic)
                && last_loud.elapsed() > Duration::from_millis(500)
                && last_check.elapsed() > Duration::from_millis(150)
            {
                last_check = Instant::now();
                // Dos veces seguidas: al empezar a sonar, el medidor se adelanta a la captura.
                match sounding_output(source)? {
                    Some(id) if output.as_ref() != Some(&id) => {
                        missed += 1;
                        if missed >= 2 {
                            *output = Some(id);
                            break;
                        }
                    }
                    _ => missed = 0,
                }
            }
            if chunk.is_empty() {
                continue;
            }
            if !muted.load(Relaxed) && tx.send(chunk).is_err() {
                break;
            }
        }
        client.stop_stream()?;
        Ok(())
    }
}

#[cfg(not(windows))]
mod platform {
    // ponytail: falta macOS. Micrófono con AVAudioEngine y apps con Core Audio
    // process taps (macOS 14.4+); el resto de la app no cambia.
    use super::*;

    pub fn pid_alive(_: u32) -> bool {
        true
    }
    pub fn active_apps() -> anyhow::Result<Vec<AppAudio>> {
        Ok(vec![])
    }
    pub fn installed_apps() -> anyhow::Result<Vec<Installed>> {
        Ok(vec![])
    }
    pub fn running_path(_: &str) -> Option<String> {
        None
    }
    pub fn icon(_: &str) -> anyhow::Result<Vec<u8>> {
        anyhow::bail!("los iconos todavía no están implementados en este sistema")
    }
    pub fn capture(_: Source, _: &mut Option<String>, _: &AtomicBool, _: &AtomicBool, _: &Tx) -> anyhow::Result<()> {
        anyhow::bail!("la captura de audio todavía no está implementada en este sistema")
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// Depende de lo instalado, pero Edge viene con Windows.
    #[test]
    fn lists_installed_apps() {
        let apps = installed_apps().unwrap();
        println!("{apps:#?}");
        assert!(apps.iter().any(|a| a.name.eq_ignore_ascii_case("msedge.exe")));
        let edge = apps.iter().find(|a| a.name.eq_ignore_ascii_case("msedge.exe")).unwrap();
        assert!(icon(&format!("shell:AppsFolder\\{}", edge.id)).unwrap().starts_with(b"\x89PNG"));
        assert!(icon("C:\\no existe.exe").is_err());
        assert!(apps.iter().all(|a| a.name.to_lowercase().ends_with(".exe") && !a.label.is_empty()));
    }

    /// Usa el audio real del equipo (dice una frase por los parlantes):
    /// `cargo test -- --ignored captures_app`
    #[test]
    #[ignore]
    fn captures_app_audio() {
        let mut child = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", "Add-Type -AssemblyName System.Speech; $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; 1..4 | % { $s.Speak('hola, esto es una prueba de eco') }"])
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_secs(2));
        let apps = active_apps().unwrap();
        println!("{apps:#?}");
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let (mic_tx, mut mic_rx) = tokio::sync::mpsc::unbounded_channel();
        let muted = Arc::new(AtomicBool::new(false));
        spawn(Source::App(child.id()), stop.clone(), muted.clone(), tx, |e| panic!("{e}"));
        spawn(Source::Mic, stop.clone(), muted, mic_tx, |e| println!("mic: {e}"));
        std::thread::sleep(Duration::from_secs(4));
        stop.store(true, Relaxed);
        let drain = |rx: &mut tokio::sync::mpsc::UnboundedReceiver<Vec<u8>>| {
            let mut all = vec![];
            while let Some(c) = rx.blocking_recv() {
                all.extend(c);
            }
            let peak = all
                .chunks_exact(2)
                .map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs())
                .max();
            (all.len() as f32 / BYTES_PER_SEC as f32, peak)
        };
        let app = drain(&mut rx);
        println!("app: {app:?}  mic: {:?}", drain(&mut mic_rx));
        let _ = child.kill();
        assert!(app.0 > 2.0 && app.1.unwrap() > 500);
        assert!(apps.iter().any(|a| a.pid == child.id() && a.playing));
    }

    /// Un tono casi inaudible marcado como llamada, el caso de WhatsApp. Usa el audio del equipo:
    /// `cargo test -- --ignored captures_calls`
    #[test]
    #[ignore]
    fn captures_calls() {
        use wasapi::*;
        let tone = std::thread::spawn(|| {
            let _com = windows_core::init_mta().unwrap();
            let role = Role::Communications;
            let device = DeviceEnumerator::new().unwrap().get_default_device_for_role(Direction::Render, role).unwrap();
            let mut client = device.get_iaudioclient().unwrap();
            let call = AudioClientProperties::new().set_category(StreamCategory::Communications);
            client.set_properties(call).unwrap();
            let format = WaveFormat::new(16, 16, SampleType::Int, RATE, 1, None);
            let mode = StreamMode::PollingShared { autoconvert: true, buffer_duration_hns: 2_000_000 };
            client.initialize_client(&format, Direction::Render, mode, None).unwrap();
            let render = client.get_audiorenderclient().unwrap();
            client.start_stream().unwrap();
            let mut n = 0;
            for _ in 0..120 {
                let mut samples = vec![];
                for _ in 0..client.get_available_space_in_frames().unwrap() {
                    samples.extend((((n as f32 * 0.17).sin() * 100.0) as i16).to_le_bytes());
                    n += 1;
                }
                render.write_to_device(&samples, None).unwrap();
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        spawn(Source::App(std::process::id()), stop.clone(), Default::default(), tx, |e| panic!("{e}"));
        std::thread::sleep(Duration::from_secs(4));
        stop.store(true, Relaxed);
        let mut loud = 0;
        while let Some(chunk) = rx.blocking_recv() {
            let is_loud = |b: &&[u8]| i16::from_le_bytes([b[0], b[1]]).unsigned_abs() > 5;
            loud += chunk.chunks_exact(2).filter(is_loud).count();
        }
        tone.join().unwrap();
        println!("{:.1} s con sonido", loud as f32 / RATE as f32);
        assert!(loud > RATE);
    }
}
