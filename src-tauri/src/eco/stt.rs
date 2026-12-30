//! Transcripción en vivo con Inworld STT-1.5 a través de OpenRouter (WebSocket, en alfa).
//! https://openrouter.ai/docs/guides/overview/multimodal/realtime
//! https://docs.inworld.ai/api-reference/sttAPI/speechtotext/transcribe-stream-websocket

use super::audio::{BYTES_PER_SEC, RATE};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use std::collections::VecDeque;
use std::time::Duration;
use tokio::sync::mpsc::{UnboundedReceiver, error::TryRecvError};
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::{self, Message, client::IntoClientRequest};

const ENDPOINT: &str =
    "wss://openrouter.ai/api/alpha/realtime?model=inworld/inworld-stt-1.5-realtime";
/// 100 ms.
const CHUNK: usize = BYTES_PER_SEC / 10;
/// Audio que guardamos mientras no hay conexión.
const MAX_BACKLOG: usize = BYTES_PER_SEC * 60;
/// Silencio que se envía después del último sonido: cierra la frase (Inworld corta
/// a los 768 ms). El resto no se manda, porque se cobra por audio transcripto.
const SILENCE_TAIL: Duration = Duration::from_secs(2);
/// OpenRouter corta a los 5 minutos sin tráfico.
const KEEPALIVE: Duration = Duration::from_secs(60);
/// OpenRouter corta a los 30 minutos: se cambia de conexión antes, en una pausa.
const ROTATE: Duration = Duration::from_secs(25 * 60);
const ROTATE_FORCED: Duration = Duration::from_secs(29 * 60);

#[derive(Debug, PartialEq)]
pub enum Event {
    /// Texto provisorio de la frase en curso.
    Interim(String),
    /// Frase cerrada; `at` es el inicio en ms Unix.
    Final { at: i64, text: String },
    /// Se está reintentando.
    Warning(String),
}

pub fn endpoint() -> String {
    use chrono::Datelike;
    // La variante gratis existe hasta el 31/12/2026. Desde 2027 este `if` se puede borrar.
    if chrono::Utc::now().year() < 2027 { format!("{ENDPOINT}:free") } else { ENDPOINT.into() }
}

/// Primer mensaje de cada conexión.
pub fn config(language: &str, keyterms: &[String]) -> String {
    // Un solo carácter fuera de esta lista hace que rechacen la configuración entera.
    let clean = |term: &String| {
        let ok = |c: char| c.is_alphanumeric() || ".,'():!?;-".contains(c);
        let term: String = term.chars().map(|c| if ok(c) { c } else { ' ' }).collect();
        term.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let mut room = 2000;
    let prompts: Vec<String> = keyterms
        .iter()
        .map(clean)
        .filter(|t| !t.is_empty())
        .take(100)
        .take_while(|t| {
            let n = t.chars().count();
            let fits = n <= room;
            room = room.saturating_sub(n);
            fits
        })
        .collect();
    let mut c = serde_json::json!({
        "audioEncoding": "LINEAR16",
        "sampleRateHertz": RATE,
        "numberOfChannels": 1,
        "prompts": prompts,
    });
    // Sin idioma, el modelo lo detecta solo.
    if !language.is_empty() {
        c["language"] = language.into();
    }
    serde_json::json!({"audioProtocol": "BINARY", "transcribeConfig": c}).to_string()
}

#[derive(Deserialize)]
struct ServerMsg {
    result: Option<ServerResult>,
    error: Option<ServerError>,
}

#[derive(Deserialize)]
struct ServerResult {
    transcription: Option<Transcription>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Transcription {
    #[serde(default)]
    transcript: String,
    #[serde(default)]
    is_final: bool,
}

#[derive(Debug, Deserialize)]
struct ServerError {
    #[serde(default)]
    code: serde_json::Value,
    #[serde(default)]
    message: String,
}

impl std::fmt::Display for ServerError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} [{}]", self.message, self.code)
    }
}
impl std::error::Error for ServerError {}

/// Errores que reintentar no arregla.
fn fatal(e: &anyhow::Error) -> Option<String> {
    if let Some(e) = e.downcast_ref::<ServerError>() {
        // Códigos gRPC: 3 = configuración inválida, 16 = sin autenticar.
        return (e.code == 3 || e.code == 16).then(|| format!("Inworld rechazó la conexión: {e}"));
    }
    let Some(tungstenite::Error::Http(r)) = e.downcast_ref() else { return None };
    Some(match r.status().as_u16() {
        401 => "OpenRouter rechazó la API key".into(),
        402 => "No hay saldo suficiente en OpenRouter (reserva unos US$ 1 por canal)".into(),
        403 => "Tu API key de OpenRouter no tiene acceso a realtime".into(),
        s @ (400 | 404) => format!("OpenRouter no aceptó el modelo de transcripción (HTTP {s})"),
        _ => return None,
    })
}

/// Transcribe hasta que se corta la fuente de audio. `Err` = no tiene sentido reintentar.
pub async fn run(
    url: String,
    key: String,
    config: String,
    mut audio: UnboundedReceiver<Vec<u8>>,
    on: impl Fn(Event),
) -> anyhow::Result<()> {
    let mut request = url.into_client_request()?;
    request
        .headers_mut()
        .insert("Authorization", format!("Bearer {key}").parse()?);

    let mut backlog: VecDeque<u8> = VecDeque::new();
    let mut failures = 0u32;
    loop {
        match session(&request, &config, &mut audio, &mut backlog, &mut failures, &on).await {
            Ok(true) => return Ok(()),
            Ok(false) => {} // cambio de conexión programado
            Err(e) => {
                if let Some(message) = fatal(&e) {
                    anyhow::bail!(message);
                }
                failures += 1;
                if audio.is_closed() && failures > 3 {
                    anyhow::bail!("no se pudo transcribir el final de la sesión: {e}");
                }
                on(Event::Warning(format!("Reconectando la transcripción ({e})")));
                tokio::time::sleep(Duration::from_secs(1 << failures.min(4))).await;
            }
        }
    }
}

/// Una conexión. `Ok(true)` = la fuente terminó y se transcribió todo;
/// `Ok(false)` = hay que seguir en una conexión nueva.
// ponytail: si la conexión se cae se pierde el audio enviado y todavía sin texto (~1 s);
// para recuperarlo habría que guardar y reenviar el audio de la frase en curso.
async fn session(
    request: &tungstenite::handshake::client::Request,
    config: &str,
    audio: &mut UnboundedReceiver<Vec<u8>>,
    backlog: &mut VecDeque<u8>,
    failures: &mut u32,
    on: &impl Fn(Event),
) -> anyhow::Result<bool> {
    let connect = tokio_tungstenite::connect_async(request.clone());
    let (ws, _) = tokio::time::timeout(Duration::from_secs(10), connect).await??;
    let (mut tx, mut rx) = ws.split();
    tx.send(Message::text(config)).await?;

    let mut tick = tokio::time::interval(Duration::from_millis(100));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // Frase en curso: cada provisorio reemplaza al anterior.
    let mut turn: Option<(i64, String)> = None;
    let mut ended = false;
    let mut closing: Option<Instant> = None;
    let opened = Instant::now();
    let (mut last_audio, mut last_sound, mut last_sent) = (opened, opened, opened);

    let result: anyhow::Result<bool> = async {
        loop {
            tokio::select! {
                msg = rx.next() => {
                    let msg = match msg {
                        Some(Ok(Message::Text(t))) => t.to_string(),
                        Some(Ok(Message::Binary(b))) => String::from_utf8_lossy(&b).into_owned(),
                        // Después de closeStream el servidor termina y corta.
                        None | Some(Ok(Message::Close(_)) | Err(_)) if closing.is_some() => return Ok(ended),
                        Some(Ok(Message::Close(Some(f)))) => anyhow::bail!("conexión cerrada: {} {}", f.code, f.reason),
                        None | Some(Ok(Message::Close(None))) => anyhow::bail!("conexión cerrada"),
                        Some(Ok(_)) => continue,
                        Some(Err(e)) => return Err(e.into()),
                    };
                    let Ok(m) = serde_json::from_str::<ServerMsg>(&msg) else { continue };
                    if let Some(e) = m.error { return Err(e.into()); }
                    let Some(r) = m.result else { continue };
                    *failures = 0;
                    let Some(t) = r.transcription else { continue };
                    let text = t.transcript.trim();
                    let at = turn.as_ref().map_or_else(|| chrono::Utc::now().timestamp_millis(), |t| t.0);
                    if t.is_final {
                        turn = None;
                        if !text.is_empty() { on(Event::Final { at, text: text.into() }); }
                    } else if !text.is_empty() {
                        turn = Some((at, text.into()));
                        on(Event::Interim(text.into()));
                    }
                }
                _ = tick.tick() => {
                    if let Some(since) = closing {
                        if since.elapsed() > Duration::from_secs(10) {
                            on(Event::Warning("La transcripción no confirmó el cierre: puede faltar el final".into()));
                            return Ok(ended);
                        }
                        continue;
                    }
                    loop {
                        match audio.try_recv() {
                            Ok(chunk) => {
                                last_audio = Instant::now();
                                if chunk.iter().any(|b| *b != 0) { last_sound = last_audio; }
                                if last_sound.elapsed() < SILENCE_TAIL { backlog.extend(chunk); }
                            }
                            Err(TryRecvError::Empty) => break,
                            Err(TryRecvError::Disconnected) => { ended = true; break }
                        }
                    }
                    if backlog.len() > MAX_BACKLOG {
                        on(Event::Warning("Se descartó audio atrasado".into()));
                        backlog.drain(..backlog.len() - MAX_BACKLOG);
                    }
                    // Una app en silencio no entrega audio: hay que ponerlo para cerrar la frase.
                    let filler = last_audio.elapsed() > Duration::from_millis(300)
                        && last_sound.elapsed() < SILENCE_TAIL;
                    if backlog.is_empty() && !ended && (filler || last_sent.elapsed() > KEEPALIVE) {
                        backlog.extend([0u8; CHUNK]);
                    }
                    // Hasta 5x tiempo real, para ponerse al día después de un corte.
                    for _ in 0..5 {
                        if backlog.is_empty() { break; }
                        let n = backlog.len().min(CHUNK);
                        let chunk: Vec<u8> = backlog.drain(..n).collect();
                        tx.send(Message::binary(chunk)).await?;
                        last_sent = Instant::now();
                    }
                    let rotate = opened.elapsed() > ROTATE_FORCED
                        || (opened.elapsed() > ROTATE && turn.is_none());
                    if (ended && backlog.is_empty()) || rotate {
                        // Si queda audio por mandar, la conexión nueva sigue desde ahí.
                        ended &= backlog.is_empty();
                        tx.send(Message::text(r#"{"closeStream":{}}"#)).await?;
                        closing = Some(Instant::now());
                    }
                }
            }
        }
    }
    .await;
    // Si se cortó a mitad de una frase, mejor el texto provisorio que nada.
    if let Some((at, text)) = turn {
        on(Event::Final { at, text });
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use tokio::net::{TcpListener, TcpStream};
    use tokio_tungstenite::WebSocketStream;

    fn transcript(text: &str, is_final: bool) -> Message {
        let t = serde_json::json!({"transcript": text, "isFinal": is_final});
        Message::text(serde_json::json!({"result": {"transcription": t}}).to_string())
    }

    async fn accept(server: &TcpListener) -> WebSocketStream<TcpStream> {
        let (s, _) = server.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(s).await.unwrap();
        let first = ws.next().await.unwrap().unwrap().into_text().unwrap().to_string();
        assert!(first.contains(r#""audioProtocol":"BINARY""#), "{first}");
        ws
    }

    #[test]
    fn config_never_breaks_the_limits() {
        let mut terms = vec!["Peñarol & Asoc. / o7_labs".to_string(), " @ ".into()];
        terms.extend((0..200).map(|_| "x".repeat(50)));
        let c: serde_json::Value = serde_json::from_str(&config("es", &terms)).unwrap();
        let c = &c["transcribeConfig"];
        let prompts: Vec<&str> =
            c["prompts"].as_array().unwrap().iter().map(|p| p.as_str().unwrap()).collect();
        assert_eq!(prompts[0], "Peñarol Asoc. o7 labs");
        assert!(prompts.iter().map(|p| p.chars().count()).sum::<usize>() <= 2000);
        assert_eq!(c["language"], "es");
        assert!(config("", &[]).find("language").is_none());
    }

    /// Servidor falso con el protocolo documentado: corta la primera conexión a mitad
    /// de una frase y después responde bien.
    #[tokio::test]
    async fn reconnects_and_keeps_every_final() {
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = server.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let mut ws = accept(&server).await;
            assert!(ws.next().await.unwrap().unwrap().is_binary());
            ws.send(transcript("antes del corte", false)).await.unwrap();
            drop(ws);

            let mut ws = accept(&server).await;
            ws.send(transcript("ho", false)).await.unwrap();
            ws.send(transcript("hola mundo", false)).await.unwrap();
            ws.send(transcript("Hola, mundo.", true)).await.unwrap();
            let mut silence = 0;
            loop {
                match ws.next().await.unwrap().unwrap() {
                    Message::Text(t) => {
                        assert_eq!(t.as_str(), r#"{"closeStream":{}}"#);
                        break;
                    }
                    _ => silence += 1,
                }
            }
            // Relleno acotado: 5 s callados no se mandan (ni se pagan) enteros.
            assert!((1..=20).contains(&silence), "{silence} bloques de silencio");
            ws.send(transcript("Chau.", true)).await.unwrap();
            ws.send(Message::text(r#"{"result":{"usage":{"transcribedAudioMs":9}}}"#)).await.unwrap();
            ws.close(None).await.unwrap();
        });

        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        tx.send(vec![1; CHUNK * 3]).unwrap();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(7)).await;
            drop(tx);
        });
        let finals = Mutex::new(vec![]);
        run(format!("ws://{address}"), "k".into(), config("es", &[]), rx, |e| {
            if let Event::Final { text, .. } = e {
                finals.lock().unwrap().push(text);
            }
        })
        .await
        .unwrap();
        handle.await.unwrap();
        assert_eq!(*finals.lock().unwrap(), ["antes del corte", "Hola, mundo.", "Chau."]);
    }

    #[tokio::test]
    async fn invalid_config_does_not_retry_forever() {
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = server.local_addr().unwrap();
        tokio::spawn(async move {
            let mut ws = accept(&server).await;
            ws.send(Message::text(r#"{"error":{"code":3,"message":"invalid"}}"#)).await.unwrap();
            let _ = ws.next().await;
        });
        let (_tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let run = run(format!("ws://{address}"), "k".into(), config("es", &[]), rx, |_| {});
        let result = tokio::time::timeout(Duration::from_secs(5), run).await.unwrap();
        assert!(result.unwrap_err().to_string().contains("invalid"));
    }

    /// La key inventada tiene que llegar a OpenRouter y volver como error claro.
    #[tokio::test]
    #[ignore = "usa internet"]
    async fn openrouter_rejects_a_bad_key() {
        let (_tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let run = run(endpoint(), "sk-or-invalida".into(), config("es", &[]), rx, |e| println!("{e:?}"));
        let result = tokio::time::timeout(Duration::from_secs(20), run).await.unwrap();
        assert!(result.unwrap_err().to_string().contains("API key"));
    }
}
