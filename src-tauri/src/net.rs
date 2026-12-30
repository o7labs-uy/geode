//! Cliente HTTP y los errores que se traducen antes de mostrarse.

use crate::i18n::t;
use anyhow::{Error, Result, anyhow};
use reqwest::blocking::{Client, RequestBuilder};
use serde_json::Value;
use std::fmt;
use std::time::Duration;

/// Error ya escrito para la persona: ninguna traducción posterior lo pisa.
#[derive(Debug)]
pub struct Human(pub String);
impl fmt::Display for Human {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Human {}
pub fn human(text: impl Into<String>) -> Error {
    Error::new(Human(text.into()))
}

#[derive(Debug)]
pub struct Http {
    pub status: u16,
    pub body: String,
}
impl fmt::Display for Http {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "HTTP {}: {}", self.status, self.body)
    }
}
impl std::error::Error for Http {}

pub fn client(timeout: Duration) -> Result<Client> {
    Ok(Client::builder().timeout(timeout).connect_timeout(Duration::from_secs(15)).user_agent("Geode").build()?)
}
/// Manda el pedido y devuelve el JSON. Un estado que no es 2xx es `Http`.
pub fn json(request: RequestBuilder) -> Result<Value> {
    let res = request.send()?;
    let status = res.status();
    let body = res.text()?;
    if !status.is_success() {
        return Err(Error::new(Http { status: status.as_u16(), body }));
    }
    serde_json::from_str(&body).map_err(|_| anyhow!("respuesta ilegible"))
}

pub fn is_offline(e: &Error) -> bool {
    if e.downcast_ref::<reqwest::Error>().is_some_and(|e| e.is_connect() || e.is_timeout() || e.is_request()) {
        return true;
    }
    let Some(e) = e.downcast_ref::<git2::Error>() else { return false };
    let msg = e.message().to_lowercase();
    e.class() == git2::ErrorClass::Net
        || ["failed to resolve", "failed to connect", "failed to send request", "timed out"].iter().any(|m| msg.contains(m))
}
fn status(e: &Error) -> u16 {
    if let Some(h) = e.downcast_ref::<Http>() {
        return h.status;
    }
    let Some(g) = e.downcast_ref::<git2::Error>() else { return 0 };
    let msg = g.message().to_lowercase();
    if g.code() == git2::ErrorCode::Auth || msg.contains("authentication replays") || msg.contains("status code: 401") || msg.contains("status code: 403") {
        401
    } else {
        0
    }
}

#[derive(Debug, PartialEq)]
pub enum Backup {
    Offline,
    Auth,
    NameTaken,
    Unknown,
}
pub fn classify_backup(e: &Error) -> Backup {
    match status(e) {
        401 | 403 => Backup::Auth,
        422 => Backup::NameTaken,
        _ if is_offline(e) => Backup::Offline,
        _ => Backup::Unknown,
    }
}
/// Traduce un fallo del respaldo. El texto crudo nunca llega a la ventana: podría traer la
/// credencial. Queda en la consola, salvo la credencial.
pub fn backup_error(e: Error) -> Error {
    if e.is::<Human>() {
        return e;
    }
    human(t(match classify_backup(&e) {
        Backup::Offline => "No hay internet. Tu cuaderno sigue guardado en este dispositivo; se respaldará cuando vuelva la conexión.",
        Backup::Auth => "Se perdió la conexión con tu cuenta. Reconectá para seguir respaldando.",
        Backup::NameTaken => "Ya tenés un respaldo con ese nombre. Probá con otro nombre de cuaderno.",
        Backup::Unknown => "No se pudo respaldar ahora. Tu cuaderno sigue guardado en este dispositivo; volvé a intentarlo en un momento.",
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_errors_are_translated_without_leaking() {
        let http = |status| Error::new(Http { status, body: "Bearer secreto".into() });
        assert_eq!(classify_backup(&http(401)), Backup::Auth);
        assert_eq!(classify_backup(&http(422)), Backup::NameTaken);
        assert_eq!(classify_backup(&http(500)), Backup::Unknown);
        assert!(!format!("{:?}", backup_error(http(500))).contains("secreto"));
        assert_eq!(backup_error(human("El código expiró")).to_string(), "El código expiró");
        // Un puerto cerrado: así se ve estar sin conexión.
        let refused = json(client(Duration::from_secs(5)).unwrap().get("http://127.0.0.1:1/")).unwrap_err();
        assert_eq!(classify_backup(&refused), Backup::Offline);
    }
}
