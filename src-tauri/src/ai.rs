//! IA de texto y dictado: OpenRouter con la clave de la persona, o el CLI oficial de su
//! suscripción (ver ai_cli.rs). Los errores del proveedor se traducen antes de mostrarse.

use crate::ai_cli::{self, Engine};
use crate::asr;
use crate::i18n::{is_en, t};
use crate::net::{Http, Human, client, human, is_offline, json};
use crate::settings::{self, Secret};
use anyhow::{Error, Result, anyhow, bail};
use base64::Engine as _;
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, LazyLock, mpsc};
use std::time::{Duration, Instant};

const OPENROUTER: &str = "https://openrouter.ai/api/v1";

/// Cuándo dejar de esperar una respuesta: por tiempo o porque la persona lo detuvo.
#[derive(Clone)]
pub struct Stop {
    pub until: Instant,
    pub cancelled: Arc<AtomicBool>,
}
impl Stop {
    pub fn after(secs: u64) -> Self {
        Self { until: Instant::now() + Duration::from_secs(secs), cancelled: Default::default() }
    }
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Relaxed)
    }
    pub fn now(&self) -> bool {
        self.is_cancelled() || Instant::now() >= self.until
    }
}

#[derive(Clone, Deserialize)]
pub struct Turn {
    pub role: String,
    pub text: String,
}

pub enum Provider {
    OpenRouter { key: String, model: String },
    Cli { engine: Engine, model: Option<String> },
}

fn language() -> &'static str {
    if is_en() { "IMPORTANT: Write your whole answer in English." } else { "IMPORTANTE: respondé siempre en español." }
}

/// Primera línea con texto, sin viñeta ni comillas.
pub fn one_line(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
    let line = line.strip_prefix(['-', '*']).filter(|r| r.starts_with(char::is_whitespace)).unwrap_or(line);
    line.trim().trim_matches(['"', '\'', '“', '”']).trim().into()
}
/// Título (primera línea) y descripción (el resto), sin rótulos.
pub fn parse_version(raw: &str) -> (String, String) {
    static TITLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(?:t[ií]tulo|title)\s*:\s*").unwrap());
    static BODY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^[-*]?\s*(?:descripci[oó]n|resumen|description|summary)\s*:\s*").unwrap());
    let raw = raw.replace('\r', "");
    let (first, rest) = raw.trim_start().split_once('\n').unwrap_or((raw.trim_start(), ""));
    (TITLE.replace(&one_line(first), "").trim().into(), BODY.replace(rest.trim(), "").trim().into())
}

impl Provider {
    /// El que eligió la persona en Ajustes.
    pub fn current() -> Result<Self> {
        let ai = settings::load()["ai"].take();
        if let Some(engine) = ai["engine"].as_str().and_then(Engine::parse) {
            let model = ai["cliModels"][engine.id()].as_str().map(Into::into);
            return Ok(Self::Cli { engine, model });
        }
        match (settings::secret(Secret::OpenRouter), ai["model"].as_str()) {
            (Some(key), Some(model)) => Ok(Self::OpenRouter { key, model: model.into() }),
            _ => Err(human(t("Configurá la API key y el modelo de IA en Ajustes"))),
        }
    }
    pub fn is_cli(&self) -> bool {
        matches!(self, Self::Cli { .. })
    }

    fn ask(&self, system: &str, user: &str, max_tokens: u32, temperature: f32, stop: &Stop) -> Result<String> {
        match self {
            Self::OpenRouter { key, model } => {
                let messages = json!([{"role": "system", "content": system}, {"role": "user", "content": user}]);
                chat(key, model, messages, max_tokens, temperature, stop)
            }
            Self::Cli { engine, model } => ai_cli::run(*engine, system, user, model.as_deref(), false, stop),
        }
    }
    pub fn message(&self, diff: &str) -> Result<String> {
        let system = format!("{}\n\n{}", include_str!("prompts/message.txt"), language());
        Ok(one_line(&self.ask(&system, diff, 300, 0.2, &Stop::after(120))?))
    }
    pub fn version(&self, diff: &str, stop: &Stop) -> Result<(String, String)> {
        let system = format!("{}\n\n{}", include_str!("prompts/version.txt"), language());
        Ok(parse_version(&self.ask(&system, diff, 500, 0.2, stop)?))
    }
    pub fn write(&self, instruction: &str, selection: &str, before: &str) -> Result<String> {
        let default = if is_en() {
            "If there is no selected text or context to follow, write in English."
        } else {
            "Si no hay texto seleccionado ni contexto que seguir, escribí en español."
        };
        let system = format!("{}\n- {default}", include_str!("prompts/writer.txt"));
        let user = if selection.trim().is_empty() {
            format!("Instrucción: {instruction}\n\nContexto previo (tu respuesta continúa donde termina):\n{before}")
        } else {
            format!("Instrucción: {instruction}\n\nTexto seleccionado:\n{selection}")
        };
        self.ask(&system, &user, 1000, 0.7, &Stop::after(120))
    }
    /// Próximo mensaje de una conversación. Sin herramientas propias del proveedor.
    pub fn converse(&self, system: &str, turns: &[Turn], stop: &Stop) -> Result<String> {
        match self {
            Self::OpenRouter { key, model } => {
                let mut messages = vec![json!({"role": "system", "content": system})];
                messages.extend(turns.iter().map(|m| json!({"role": m.role, "content": m.text})));
                chat(key, model, messages.into(), 8000, 0.2, stop)
            }
            Self::Cli { engine, model } => {
                let who = |m: &Turn| if m.role == "user" { "USUARIO" } else { "AGENTE" };
                let talk: Vec<_> = turns.iter().map(|m| format!("### {}\n{}", who(m), m.text)).collect();
                let system = format!("{system}\n\nAbajo va la conversación. Escribí solo tu próximo mensaje como AGENTE, sin encabezado.");
                ai_cli::run(*engine, &system, &talk.join("\n\n"), model.as_deref(), true, stop)
            }
        }
    }

    /// Traduce un fallo a algo que se pueda entender y resolver.
    pub fn error(&self, e: Error, fallback: Option<String>) -> Error {
        match self {
            Self::Cli { engine, .. } => ai_cli::human_error(*engine, e),
            Self::OpenRouter { .. } => openrouter_error(e, fallback),
        }
    }
}

fn chat(key: &str, model: &str, messages: Value, max_tokens: u32, temperature: f32, stop: &Stop) -> Result<String> {
    let left = stop.until.saturating_duration_since(Instant::now());
    let request = client(left.max(Duration::from_secs(1)))?
        .post(format!("{OPENROUTER}/chat/completions"))
        .bearer_auth(key)
        .header("X-Title", "Geode")
        .json(&json!({"model": model, "max_tokens": max_tokens, "temperature": temperature, "messages": messages}));
    // En otro hilo, para poder soltarlo apenas la persona lo detiene.
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || tx.send(json(request)));
    let answer = loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(answer) => break answer?,
            Err(mpsc::RecvTimeoutError::Timeout) if !stop.is_cancelled() => {}
            Err(_) => bail!("cancelado"),
        }
    };
    let text = answer["choices"][0]["message"]["content"].as_str().unwrap_or_default().trim();
    if text.is_empty() { Err(anyhow!("respuesta vacía")) } else { Ok(text.into()) }
}

fn openrouter_error(e: Error, fallback: Option<String>) -> Error {
    if e.is::<Human>() {
        return e;
    }
    let status = e.downcast_ref::<Http>().map_or(0, |h| h.status);
    human(match status {
        404 => t("La sugerencia de IA no está disponible: el modelo configurado ya no existe en OpenRouter. Revisá el modelo en Ajustes → IA."),
        401 | 403 => t("La sugerencia de IA no está disponible: la API key de OpenRouter fue rechazada. Revisá la API key en Ajustes → IA."),
        _ if is_offline(&e) => t("La sugerencia de IA no está disponible: no se pudo contactar a OpenRouter. Probá de nuevo en un momento."),
        _ => fallback.unwrap_or_else(|| {
            t("La sugerencia de IA no está disponible en este momento. Podés escribir el nombre y la descripción a mano.")
        }),
    })
}

// ── OpenRouter: modelos, gasto y dictado ─────────────────────────────────────────

pub fn list_models(key: Option<&str>) -> Result<Vec<Value>> {
    let mut request = client(Duration::from_secs(30))?.get(format!("{OPENROUTER}/models"));
    if let Some(key) = key {
        request = request.bearer_auth(key);
    }
    let list = json(request).map_err(|e| openrouter_error(e, None))?;
    let model = |m: &Value| {
        let audio = m["architecture"]["input_modalities"].as_array().is_some_and(|a| a.iter().any(|x| x == "audio"));
        json!({
            "id": m["id"],
            "name": if m["name"].is_null() { &m["id"] } else { &m["name"] },
            "promptPrice": m["pricing"]["prompt"],
            "completionPrice": m["pricing"]["completion"],
            "contextLength": m["context_length"],
            "audioInput": audio,
        })
    };
    Ok(list["data"].as_array().into_iter().flatten().map(model).collect())
}

pub fn usage(key: &str) -> Result<Value> {
    let request = client(Duration::from_secs(10))?.get(format!("{OPENROUTER}/auth/key")).bearer_auth(key);
    let d = json(request).map_err(|e| openrouter_error(e, None))?["data"].take();
    Ok(json!({"label": d["label"], "usage": d["usage"].as_f64().unwrap_or(0.), "limit": d["limit"]}))
}

const DICTATION: [&str; 5] = [
    "google/gemini-2.5-flash",
    "google/gemini-2.5-flash-lite",
    "google/gemini-2.0-flash-001",
    "openai/gpt-4o-mini-audio-preview",
    "openai/gpt-4o-audio-preview",
];
/// El configurado si entiende audio; si no, uno de los preferidos; si no, el más barato.
fn pick_dictation(models: &[Value], configured: Option<&str>) -> Option<String> {
    let audio: Vec<&Value> = models.iter().filter(|m| m["audioInput"] == true).collect();
    let has = |id: &&str| audio.iter().any(|m| m["id"] == **id);
    let price = |m: &Value| m["promptPrice"].as_str().and_then(|p| p.parse::<f64>().ok()).unwrap_or(f64::INFINITY);
    let cheapest = || audio.iter().min_by(|a, b| price(a).total_cmp(&price(b))).and_then(|m| m["id"].as_str());
    configured.into_iter().chain(DICTATION).find(has).or_else(cheapest).map(Into::into)
}

pub fn transcribe(wav_base64: &str) -> Result<String> {
    if asr::engine() == asr::Engine::Local {
        return asr::transcribe(&base64::prelude::BASE64_STANDARD.decode(wav_base64)?).map_err(|e| {
            if e.is::<Human>() {
                return e;
            }
            eprintln!("[transcripción] {e:#}");
            human(t("No se pudo transcribir el audio ahora. Probá de nuevo en un momento."))
        });
    }
    let key = settings::secret(Secret::OpenRouter)
        .ok_or_else(|| human(t("Para dictar, configurá tu clave de OpenRouter en Ajustes → IA.")))?;
    if wav_base64.is_empty() {
        return Ok(String::new());
    }
    let config = settings::load();
    let model = pick_dictation(&list_models(Some(&key))?, config["ai"]["dictationModel"].as_str())
        .ok_or_else(|| human(t("OpenRouter no ofrece ahora ningún modelo que entienda audio. Probá más tarde.")))?;
    let hint = if is_en() { "" } else { " (normalmente español rioplatense)" };
    let messages = json!([
        {"role": "system", "content": include_str!("prompts/transcribe.txt").replace("{hint}", hint)},
        {"role": "user", "content": [
            {"type": "text", "text": "Transcribí este audio."},
            {"type": "input_audio", "input_audio": {"data": wav_base64, "format": "wav"}},
        ]},
    ]);
    static SILENCE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^\(?(sin voz|silencio|no speech|\[silencio\])\)?\.?$").unwrap());
    match chat(&key, &model, messages, 2000, 0., &Stop::after(120)) {
        Ok(text) if SILENCE.is_match(&text) => Ok(String::new()),
        Err(e) if e.to_string() == "respuesta vacía" => Ok(String::new()),
        Ok(text) => Ok(text),
        Err(e) => Err(human(t(match e.downcast_ref::<Http>().map_or(0, |h| h.status) {
            401 | 403 => "No se pudo dictar: la clave de OpenRouter fue rechazada. Revisala en Ajustes → IA.",
            402 => "No se pudo dictar: tu cuenta de OpenRouter no tiene saldo suficiente.",
            404 => "No se pudo dictar: el modelo de dictado ya no existe. Elegí otro en Ajustes → IA.",
            _ if is_offline(&e) => "No se pudo dictar: no hay conexión con OpenRouter. Probá de nuevo en un momento.",
            _ => "No se pudo transcribir el audio ahora. Probá de nuevo en un momento.",
        }))),
    }
}

// ── Ajustes de IA ────────────────────────────────────────────────────────────────

pub fn config() -> Value {
    config_of(settings::load()["ai"].take(), settings::secret(Secret::OpenRouter).is_some())
}
fn config_of(ai: Value, has_key: bool) -> Value {
    let engine = ai["engine"].as_str().and_then(Engine::parse);
    let ready = engine.is_some() || (has_key && ai["model"].is_string());
    json!({
        // Quien ya eligió motor la quiere usar; apagada solo si se la apagó a mano.
        "enabled": ai["enabled"].as_bool().unwrap_or(ready),
        "engine": engine.map_or("openrouter", Engine::id),
        "ready": ready,
        "cliModels": if ai["cliModels"].is_object() { ai["cliModels"].clone() } else { json!({}) },
        "model": ai["model"],
        "dictationModel": ai["dictationModel"],
        "hasKey": has_key,
    })
}
pub fn ready() -> bool {
    let c = config();
    c["enabled"] == true && c["ready"] == true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_cleaned() {
        assert_eq!(one_line("\n- \"Reunión de marketing\"\nmás"), "Reunión de marketing");
        let (title, body) = parse_version("Título: Plan de obra\r\n\r\nDescripción: - Suma el baño\n- Quita el patio");
        assert_eq!((title.as_str(), body.as_str()), ("Plan de obra", "- Suma el baño\n- Quita el patio"));
        assert_eq!(parse_version("  \n"), Default::default());
    }

    #[test]
    fn choosing_an_engine_turns_it_on() {
        let on = |ai, key| config_of(ai, key)["enabled"] == true;
        assert!(on(json!({"engine": "claude"}), false));
        assert!(on(json!({"model": "x/y"}), true));
        assert!(!on(json!({"engine": "claude", "enabled": false}), false)); // apagada a mano
        assert!(!on(json!({}), true) && !on(Value::Null, false)); // la clave sola puede ser para transcribir
    }

    #[test]
    fn dictation_model() {
        let m = |id: &str, audio: bool, price: &str| json!({"id": id, "audioInput": audio, "promptPrice": price});
        let models = [m("caro", true, "0.5"), m("barato", true, "0.1"), m("mudo", false, "0")];
        assert_eq!(pick_dictation(&models, Some("caro")).unwrap(), "caro");
        assert_eq!(pick_dictation(&models, Some("mudo")).unwrap(), "barato");
        assert_eq!(pick_dictation(&[m(DICTATION[1], true, "9"), m("barato", true, "0")], None).unwrap(), DICTATION[1]);
        assert!(pick_dictation(&[], None).is_none());
    }
}
