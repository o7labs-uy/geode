//! Transcripción en esta computadora: el modelo Parakeet v3 de NVIDIA (CC BY 4.0) con el motor
//! sherpa-onnx. El motor viene con Geode; el modelo se descarga una vez, cuando la persona lo pide.
//! El audio no sale del equipo ni se guarda.

use crate::core::{self, lock};
use crate::i18n::t;
use crate::net::{Human, client, human, is_offline};
use crate::settings::{self, Secret};
use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sherpa_onnx::{
    OfflineRecognizer, OfflineRecognizerConfig, OfflineTransducerModelConfig, SileroVadModelConfig, VadModelConfig,
    VoiceActivityDetector,
};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::Emitter;

pub const RATE: usize = 16_000;

const BASE: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/";
const MODEL: &str = "sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8";
/// Archivo publicado, tamaño y SHA-256: si no coincide, no se usa.
const MODEL_ARCHIVE: (&str, u64, &str) = (
    "sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8.tar.bz2",
    488_140_948,
    "45894326b0394a80b928be7f80dad937e94275acd0ebbd8de356c95f4d539f9d",
);
const VAD_FILE: (&str, u64, &str) =
    ("silero_vad.onnx", 643_854, "9e2449e1087496d8d4caba907f23e0bd3f78d91fa552479bb9c23ac09cbb1fd6");
/// Lo que se usa del paquete. `ort.config` lo lee el motor al cargar el modelo.
const FILES: [&str; 6] =
    ["encoder.int8.onnx", "encoder.int8.weights", "decoder.int8.onnx", "joiner.int8.onnx", "tokens.txt", "ort.config"];

/// Muestras que mira el detector por vez (32 ms).
const WINDOW: usize = 512;

/// Cuánto queda cargado el modelo (~1,2 GB de RAM) después de usarlo.
const IDLE: Duration = Duration::from_secs(5 * 60);

// ── Con qué se transcribe ────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    Local,
    OpenRouter,
}
fn choose(chosen: Option<&str>, installed: bool, has_key: bool) -> Engine {
    match chosen {
        Some("local") => Engine::Local,
        Some("openrouter") => Engine::OpenRouter,
        // Sin elegir: local. Quien ya transcribía con su clave sigue igual hasta bajar el modelo.
        _ if has_key && !installed => Engine::OpenRouter,
        _ => Engine::Local,
    }
}
fn has_key() -> bool {
    settings::secret(Secret::OpenRouter).is_some()
}
pub fn engine() -> Engine {
    choose(settings::load()["ai"]["transcriber"].as_str(), installed(), has_key())
}
pub fn set_engine(id: &str) -> Result<()> {
    ensure!(["local", "openrouter"].contains(&id), "motor de transcripción desconocido");
    settings::set("ai", "transcriber", id.into())?;
    changed();
    Ok(())
}

// ── Estado y descarga ────────────────────────────────────────────────────────────

#[derive(Default)]
struct Download {
    /// "downloading" o "installing"; vacío si no hay nada en curso.
    stage: &'static str,
    percent: u64,
    error: Option<String>,
}
static DOWNLOAD: Mutex<Download> = Mutex::new(Download { stage: "", percent: 0, error: None });
static CANCEL: AtomicBool = AtomicBool::new(false);

fn dir() -> PathBuf {
    settings::dir().join("transcripcion")
}
fn installed_in(dir: &Path) -> bool {
    FILES.iter().all(|f| dir.join(MODEL).join(f).is_file()) && dir.join(VAD_FILE.0).is_file()
}
fn installed() -> bool {
    installed_in(&dir())
}

/// La forma la fija `AsrStatus` en src/shared/ipc.ts.
pub fn status() -> Value {
    let (installed, has_key) = (installed(), has_key());
    let engine = choose(settings::load()["ai"]["transcriber"].as_str(), installed, has_key);
    let d = lock(&DOWNLOAD);
    json!({
        "engine": engine,
        "ready": if engine == Engine::Local { installed } else { has_key },
        "state": if !d.stage.is_empty() { d.stage } else if installed { "ready" } else { "missing" },
        "percent": d.percent,
        "error": d.error,
        "megabytes": (MODEL_ARCHIVE.1 + VAD_FILE.1) / 1_000_000,
    })
}
/// Avisa a las dos ventanas que lo muestran.
fn changed() {
    core::emit("geode:asr-changed", status());
    if let Some(app) = core::APP.get() {
        let _ = app.emit_to("eco", "asr", status());
    }
}
fn stage(stage: &'static str, percent: u64) {
    {
        let mut d = lock(&DOWNLOAD);
        if (d.stage, d.percent) == (stage, percent) {
            return;
        }
        (d.stage, d.percent) = (stage, percent);
    }
    changed();
}

/// Empieza a bajar el modelo. Vuelve enseguida; el avance llega por `changed`.
pub fn download() {
    {
        let mut d = lock(&DOWNLOAD);
        if !d.stage.is_empty() || installed() {
            return;
        }
        *d = Download { stage: "downloading", ..Default::default() };
    }
    CANCEL.store(false, Relaxed);
    changed();
    std::thread::spawn(|| {
        let result = install(&dir());
        let cancelled = CANCEL.load(Relaxed);
        let error = result.err().filter(|_| !cancelled).map(|e| {
            eprintln!("[transcripción] {e:#}");
            match e.downcast::<Human>() {
                Ok(h) => h.0,
                Err(e) if is_offline(&e) => t("No hay conexión. Lo que ya se descargó no se pierde: probá de nuevo."),
                Err(_) => t("No se pudo descargar la transcripción. Fijate que haya 1,5 GB libres en el disco y probá de nuevo."),
            }
        });
        *lock(&DOWNLOAD) = Download { error, ..Default::default() };
        changed();
    });
}
pub fn cancel() {
    CANCEL.store(true, Relaxed);
}
/// Borra el modelo para liberar el espacio.
pub fn remove() -> Result<()> {
    ensure!(lock(&DOWNLOAD).stage.is_empty(), t("La descarga está en curso"));
    let mut loaded = lock(&LOADED);
    if loaded.as_ref().is_some_and(|(r, _)| Arc::strong_count(r) > 1) {
        bail!(t("La transcripción se está usando. Terminala y probá de nuevo."));
    }
    *loaded = None;
    match fs::remove_dir_all(dir()) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    drop(loaded);
    changed();
    Ok(())
}

fn install(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir)?;
    fetch(BASE, VAD_FILE, dir, |_| {})?;
    let archive = fetch(BASE, MODEL_ARCHIVE, dir, |done| stage("downloading", done * 100 / MODEL_ARCHIVE.1))?;
    stage("installing", 0);
    // Se arma aparte y se renombra al final: a medio instalar nunca parece listo.
    let tmp = dir.join("instalando");
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp)?;
    unpack(File::open(&archive)?, &tmp)?;
    let _ = fs::remove_dir_all(dir.join(MODEL));
    fs::rename(&tmp, dir.join(MODEL))?;
    let _ = fs::remove_file(archive);
    Ok(())
}

/// Baja un archivo y comprueba su firma. Si una descarga anterior se cortó, sigue desde ahí.
fn fetch(base: &str, (name, size, sha): (&str, u64, &str), dir: &Path, progress: impl Fn(u64)) -> Result<PathBuf> {
    let (file, part) = (dir.join(name), dir.join(format!("{name}.part")));
    if file.is_file() {
        return Ok(file);
    }
    let mut done = fs::metadata(&part).map_or(0, |m| m.len());
    if done > size {
        done = 0;
    }
    if done < size {
        // El tiempo de espera es por lectura, no de toda la descarga.
        let request = client(Duration::from_secs(60))?.get(format!("{base}{name}"));
        let mut res = request.header("Range", format!("bytes={done}-")).send()?.error_for_status()?;
        if res.status() != 206 {
            done = 0; // el servidor lo manda entero
        }
        let mut out = File::options().create(true).append(done > 0).write(true).truncate(done == 0).open(&part)?;
        let mut buf = vec![0; 1 << 16];
        loop {
            ensure!(!CANCEL.load(Relaxed), "cancelada");
            let n = res.read(&mut buf)?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])?;
            done += n as u64;
            ensure!(done <= size, "llegó más de lo esperado");
            progress(done);
        }
        out.sync_all()?;
        ensure!(done == size, human(t("La descarga se cortó. Lo que ya se descargó no se pierde: probá de nuevo.")));
    }
    let mut hash = Sha256::new();
    std::io::copy(&mut File::open(&part)?, &mut hash)?;
    if format!("{:x}", hash.finalize()) != sha {
        fs::remove_file(&part)?;
        return Err(human(t("El archivo descargado llegó dañado. Probá de nuevo.")));
    }
    fs::rename(&part, &file)?;
    Ok(file)
}

/// Saca del paquete solo lo que se usa, por nombre: ninguna ruta de adentro decide dónde se escribe.
fn unpack(archive: impl Read, to: &Path) -> Result<()> {
    let mut found = 0;
    for entry in tar::Archive::new(bzip2::read::BzDecoder::new(archive)).entries()? {
        ensure!(!CANCEL.load(Relaxed), "cancelada");
        let mut entry = entry?;
        let path = entry.path()?.into_owned();
        let Some(name) = FILES.iter().find(|f| path == Path::new(MODEL).join(f)) else { continue };
        std::io::copy(&mut entry, &mut File::create(to.join(name))?)?;
        found += 1;
    }
    ensure!(found == FILES.len(), "al paquete le faltan archivos");
    Ok(())
}

// ── Transcribir ──────────────────────────────────────────────────────────────────

static LOADED: Mutex<Option<(Arc<OfflineRecognizer>, Instant)>> = Mutex::new(None);

/// El modelo cargado. Lo comparten el dictado y los dos canales de una llamada.
fn recognizer(dir: &Path) -> Result<Arc<OfflineRecognizer>> {
    let mut loaded = lock(&LOADED);
    if let Some((r, used)) = &mut *loaded {
        *used = Instant::now();
        return Ok(r.clone());
    }
    if !installed_in(dir) {
        return Err(human(t("Para transcribir, descargá primero la transcripción en Ajustes → Inteligencia artificial.")));
    }
    let file = |name: &str| Some(dir.join(MODEL).join(name).to_string_lossy().into_owned());
    let mut config = OfflineRecognizerConfig::default();
    config.model_config.transducer = OfflineTransducerModelConfig {
        encoder: file("encoder.int8.onnx"),
        decoder: file("decoder.int8.onnx"),
        joiner: file("joiner.int8.onnx"),
    };
    config.model_config.tokens = file("tokens.txt");
    config.model_config.model_type = Some("nemo_transducer".into());
    config.model_config.num_threads = 2; // que no compita con la videollamada
    let r = Arc::new(OfflineRecognizer::create(&config).context("no se pudo cargar el modelo")?);
    *loaded = Some((r.clone(), Instant::now()));
    drop(loaded);
    std::thread::spawn(|| {
        loop {
            std::thread::sleep(Duration::from_secs(30));
            let mut loaded = lock(&LOADED);
            match &mut *loaded {
                Some((r, used)) if Arc::strong_count(r) > 1 => *used = Instant::now(),
                Some((_, used)) if used.elapsed() < IDLE => {}
                _ => {
                    *loaded = None;
                    return;
                }
            }
        }
    });
    Ok(r)
}

/// Corta el audio en frases y transcribe cada una.
struct Phrases {
    recognizer: Arc<OfflineRecognizer>,
    vad: VoiceActivityDetector,
}
impl Phrases {
    fn new(dir: &Path) -> Result<Self> {
        let recognizer = recognizer(dir)?;
        let config = VadModelConfig {
            silero_vad: SileroVadModelConfig {
                model: Some(dir.join(VAD_FILE.0).to_string_lossy().into_owned()),
                threshold: 0.5,
                min_silence_duration: 0.5,
                min_speech_duration: 0.25,
                window_size: WINDOW as i32,
                max_speech_duration: 20.,
            },
            sample_rate: RATE as i32,
            num_threads: 1,
            ..Default::default()
        };
        let vad = VoiceActivityDetector::create(&config, 60.).context("no se pudo cargar el detector de voz")?;
        Ok(Self { recognizer, vad })
    }
    /// De a una ventana: con bloques más grandes, el detector marca tarde el comienzo de la
    /// frase y se pierden sus primeras palabras.
    fn feed(&self, audio: &[f32], mut on: impl FnMut(usize, String)) {
        for window in audio.chunks(WINDOW) {
            self.vad.accept_waveform(window);
            self.ready(&mut on);
        }
    }
    /// Cierra la frase que quedó abierta.
    fn finish(&self, on: impl FnMut(usize, String)) {
        self.vad.flush();
        self.ready(on);
    }
    /// Las frases que ya cerraron: muestra donde empieza cada una y su texto.
    fn ready(&self, mut on: impl FnMut(usize, String)) {
        while let Some(phrase) = self.vad.front() {
            let stream = self.recognizer.create_stream();
            stream.accept_waveform(RATE as i32, phrase.samples());
            self.recognizer.decode(&stream);
            let text = stream.get_result().map(|r| r.text.trim().to_string()).unwrap_or_default();
            if !text.is_empty() {
                on(phrase.start().max(0) as usize, text);
            }
            self.vad.pop();
        }
    }
}

fn samples(pcm: &[u8]) -> Vec<f32> {
    pcm.chunks_exact(2).map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.).collect()
}

/// Un dictado entero: WAV mono de 16 bits y 16 kHz, como lo arma `encodeWav`.
pub fn transcribe(wav: &[u8]) -> Result<String> {
    transcribe_in(&dir(), wav)
}
fn transcribe_in(dir: &Path, wav: &[u8]) -> Result<String> {
    ensure!(wav.len() >= 44 && wav.starts_with(b"RIFF"), "audio inválido");
    let phrases = Phrases::new(dir)?;
    let mut out: Vec<String> = vec![];
    phrases.feed(&samples(&wav[44..]), |_, text| out.push(text));
    phrases.finish(|_, text| out.push(text));
    Ok(out.join(" "))
}

#[derive(Debug, PartialEq)]
pub enum Live {
    /// Alguien empezó (o dejó) de hablar: la frase sale recién cuando termina.
    Speaking(bool),
    /// Frase cerrada; `at` es el inicio en ms Unix.
    Phrase { at: i64, text: String },
}

/// Transcribe hasta que se corta la fuente de audio. Ocupa el hilo.
pub fn listen(audio: tokio::sync::mpsc::UnboundedReceiver<Vec<u8>>, on: impl FnMut(Live)) -> Result<()> {
    listen_in(&dir(), audio, on)
}
fn listen_in(dir: &Path, mut audio: tokio::sync::mpsc::UnboundedReceiver<Vec<u8>>, mut on: impl FnMut(Live)) -> Result<()> {
    use tokio::sync::mpsc::error::TryRecvError;
    let now = || chrono::Utc::now().timestamp_millis();
    let mut start = now();
    let phrases = Phrases::new(dir)?;
    let ms = |samples: usize| (samples * 1000 / RATE) as i64;
    let (mut fed, mut speaking, mut last_audio) = (0, false, Instant::now());
    loop {
        let (chunk, ended) = match audio.try_recv() {
            Ok(pcm) => {
                last_audio = Instant::now();
                (samples(&pcm), false)
            }
            Err(TryRecvError::Disconnected) => (vec![], true),
            Err(TryRecvError::Empty) => {
                // Una app en silencio no entrega audio: se completa para que la frase cierre y
                // para que las muestras sigan marcando la hora.
                let mut behind = now() - start - ms(fed);
                if behind > 5000 {
                    start += behind - 1000; // la computadora estuvo suspendida
                    behind = 1000;
                }
                // Mientras llega audio no se completa nada: caería en medio de una palabra.
                if behind <= 300 || last_audio.elapsed() < Duration::from_millis(300) {
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                }
                (vec![0.; (behind - 200) as usize * RATE / 1000], false)
            }
        };
        let phrase = |first, text| on(Live::Phrase { at: start + ms(first), text });
        if ended {
            phrases.finish(phrase);
        } else {
            phrases.feed(&chunk, phrase);
            fed += chunk.len();
        }
        let detected = !ended && phrases.vad.detected();
        if detected && !speaking {
            on(Live::Speaking(true));
        }
        if speaking && !detected {
            on(Live::Speaking(false));
        }
        speaking = detected;
        if ended {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn local_unless_it_would_break_who_already_had_a_key() {
        assert_eq!(choose(None, false, false), Engine::Local);
        assert_eq!(choose(None, false, true), Engine::OpenRouter);
        assert_eq!(choose(None, true, true), Engine::Local);
        assert_eq!(choose(Some("local"), false, true), Engine::Local);
        assert_eq!(choose(Some("openrouter"), true, false), Engine::OpenRouter);
        assert_eq!(serde_json::to_value(Engine::OpenRouter).unwrap(), "openrouter");
    }

    /// Responde una vez y devuelve el pedido.
    fn serve(response: Vec<u8>) -> (String, std::thread::JoinHandle<String>) {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/", server.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let (mut s, _) = server.accept().unwrap();
            let mut buf = [0; 4096];
            let n = s.read(&mut buf).unwrap();
            s.write_all(&response).unwrap();
            String::from_utf8_lossy(&buf[..n]).to_lowercase()
        });
        (base, handle)
    }
    const HELLO: (&str, u64, &str) =
        ("hola", 4, "b221d9dbb083a7f33428d7c2a3c3198ae925614d70210e28716ccaa7cd4ddb79"); // sha256("hola")

    #[test]
    fn resumes_a_download_and_rejects_a_damaged_one() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("hola.part"), "ho").unwrap();
        let (base, server) = serve(b"HTTP/1.1 206 Partial Content\r\nContent-Length: 2\r\nConnection: close\r\n\r\nla".to_vec());
        let file = fetch(&base, HELLO, dir.path(), |_| {}).unwrap();
        assert!(server.join().unwrap().contains("range: bytes=2-"));
        assert_eq!(fs::read(&file).unwrap(), b"hola");

        fs::remove_file(&file).unwrap();
        fs::write(dir.path().join("hola.part"), "xx").unwrap();
        // Sin 206 manda todo: lo anterior no se mezcla. Y lo dañado no queda.
        let (base, _s) = serve(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nmalo".to_vec());
        assert!(fetch(&base, HELLO, dir.path(), |_| {}).is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn unpacks_only_the_known_files() {
        let pack = |names: &[String]| {
            let mut tar = tar::Builder::new(bzip2::write::BzEncoder::new(vec![], bzip2::Compression::fast()));
            for name in names {
                let mut h = tar::Header::new_gnu();
                h.set_size(1);
                h.set_mode(0o644);
                h.set_cksum();
                tar.append_data(&mut h, name, &b"x"[..]).unwrap();
            }
            tar.into_inner().unwrap().finish().unwrap()
        };
        let mut names: Vec<String> = FILES.iter().map(|f| format!("{MODEL}/{f}")).collect();
        names.push(format!("{MODEL}/test_wavs/es.wav"));
        let to = tempfile::tempdir().unwrap();
        unpack(&pack(&names)[..], to.path()).unwrap();
        assert_eq!(fs::read_dir(to.path()).unwrap().count(), FILES.len());
        assert!(unpack(&pack(&names[1..])[..], to.path()).is_err());
    }

    /// Con el modelo de verdad: `ASR_DIR` es la carpeta `transcripcion` (el modelo y el detector
    /// adentro) y `ASR_WAV`, un WAV mono de 16 kHz en español.
    #[test]
    #[ignore = "necesita el modelo descargado"]
    fn transcribes_for_real() {
        let dir = PathBuf::from(std::env::var("ASR_DIR").unwrap());
        let wav = fs::read(std::env::var("ASR_WAV").unwrap()).unwrap();
        let begin = Instant::now();
        let text = transcribe_in(&dir, &wav).unwrap();
        println!("dictado ({:?}): {text}", begin.elapsed());
        let words = text.split_whitespace().count();
        assert!(words > 5);

        // Dos canales a la vez, a velocidad real, y uno deja de entregar audio sin cortarse.
        let pcm = wav[44..].to_vec();
        let begin = chrono::Utc::now().timestamp_millis();
        let channels: Vec<_> = (0..2)
            .map(|_| {
                let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
                let pcm = pcm.clone();
                std::thread::spawn(move || {
                    for chunk in pcm.chunks(RATE / 5) {
                        tx.send(chunk.to_vec()).unwrap();
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    std::thread::sleep(Duration::from_secs(3));
                });
                let dir = dir.clone();
                std::thread::spawn(move || {
                    let mut all = vec![];
                    listen_in(&dir, rx, |e| all.push((chrono::Utc::now().timestamp_millis() - begin, e))).unwrap();
                    all
                })
            })
            .collect();
        for c in channels {
            let all = c.join().unwrap();
            let mut said = 0;
            for (when, e) in &all {
                if let Live::Phrase { at, text } = e {
                    println!("{:>6} ms, salió a los {when} ms: {text}", at - begin);
                    assert!(at - begin >= -100 && at - begin < *when);
                    said += text.split_whitespace().count();
                }
            }
            // En vivo y de corrido tienen que dar casi lo mismo: si no, se está perdiendo audio.
            assert!(said.abs_diff(words) * 10 <= words, "{said} palabras en vivo, {words} de corrido");
            assert_eq!(all.last().unwrap().1, Live::Speaking(false));
        }
    }
}
