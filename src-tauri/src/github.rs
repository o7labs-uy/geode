//! GitHub por OAuth Device Flow: la persona ingresa un código en github.com y la app
//! recibe un token. No hay secreto de cliente.

use crate::i18n::t;
use crate::net::{client, human, json};
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const CLIENT_ID: &str = "Ov23liOW1wfZr6QhxLVY";
const TIMEOUT: Duration = Duration::from_secs(30);

pub struct DeviceCode {
    device: String,
    pub user: String,
    pub url: String,
    interval: u64,
    expires: u64,
}

/// Lleva las formas SSH a HTTPS, que es por donde se sube.
pub fn normalize_remote(url: &str) -> String {
    let u = url.trim();
    if let Some((host, path)) = u.strip_prefix("git@").and_then(|r| r.split_once(':')) {
        return format!("https://{host}/{path}");
    }
    if let Some(rest) = u.strip_prefix("ssh://") {
        return format!("https://{}", rest.strip_prefix("git@").unwrap_or(rest));
    }
    u.into()
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().into()
}

pub fn device_code() -> Result<DeviceCode> {
    let request = client(TIMEOUT)?
        .post("https://github.com/login/device/code")
        .header("Accept", "application/json")
        .form(&[("client_id", CLIENT_ID), ("scope", "repo")]);
    let j = json(request)?;
    if j["device_code"].is_null() {
        bail!("GitHub: {}", j["error"]);
    }
    Ok(DeviceCode {
        device: text(&j["device_code"]),
        user: text(&j["user_code"]),
        url: text(&j["verification_uri"]),
        interval: j["interval"].as_u64().unwrap_or(5),
        expires: j["expires_in"].as_u64().unwrap_or(900),
    })
}

/// Espera a que la persona autorice. Devuelve el token.
pub fn poll_token(code: &DeviceCode) -> Result<String> {
    let start = Instant::now();
    let mut wait = code.interval + 1;
    let http = client(TIMEOUT)?;
    while start.elapsed().as_secs() < code.expires {
        std::thread::sleep(Duration::from_secs(wait));
        let request = http.post("https://github.com/login/oauth/access_token").header("Accept", "application/json").form(&[
            ("client_id", CLIENT_ID),
            ("device_code", &code.device),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ]);
        let j = json(request)?;
        if let Some(token) = j["access_token"].as_str() {
            return Ok(token.into());
        }
        match j["error"].as_str().unwrap_or_default() {
            "authorization_pending" => {}
            "slow_down" => wait += 5,
            "expired_token" => return Err(human(t("El código expiró; probá de nuevo"))),
            "access_denied" => return Err(human(t("Autorización cancelada"))),
            e => bail!("GitHub: {e}"),
        }
    }
    Err(human(t("Se agotó el tiempo de autorización")))
}

fn api(request: reqwest::blocking::RequestBuilder, token: &str) -> Result<Value> {
    json(request.bearer_auth(token).header("Accept", "application/vnd.github+json"))
}
pub fn login(token: &str) -> Result<String> {
    Ok(text(&api(client(TIMEOUT)?.get("https://api.github.com/user"), token)?["login"]))
}
fn repo(r: &Value) -> Value {
    json!({"name": r["name"], "fullName": r["full_name"], "private": r["private"], "cloneUrl": r["clone_url"], "updatedAt": r["updated_at"]})
}
pub fn list_repos(token: &str) -> Result<Vec<Value>> {
    let url = "https://api.github.com/user/repos?per_page=100&sort=updated&affiliation=owner";
    let list = api(client(TIMEOUT)?.get(url), token)?;
    Ok(list.as_array().into_iter().flatten().map(repo).collect())
}
/// Crea un repositorio vacío: así la primera subida no choca con nada. Devuelve su URL.
pub fn create_repo(token: &str, name: &str, private: bool) -> Result<String> {
    let request = client(TIMEOUT)?.post("https://api.github.com/user/repos");
    let r = api(request.json(&json!({"name": name, "private": private, "auto_init": false})), token)?;
    let url = text(&r["clone_url"]);
    if url.is_empty() {
        bail!("GitHub no devolvió la URL del repositorio");
    }
    Ok(url)
}

#[cfg(test)]
#[test]
fn remotes_become_https() {
    for u in ["git@github.com:o/r.git", "ssh://git@github.com/o/r.git", " https://github.com/o/r.git "] {
        assert_eq!(normalize_remote(u), "https://github.com/o/r.git");
    }
}
