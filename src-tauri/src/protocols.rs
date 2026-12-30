//! `geode-vault`: imágenes y adjuntos del cuaderno (la ventana no lee el disco).
//! `geode-plugin`: el documento aislado donde corre un plugin, con su propia CSP y sin red.

use crate::{attachments::mime_for, core, git};
use anyhow::{Context, Result};
use percent_encoding::percent_decode_str;
use tauri::http::{Request, Response, StatusCode, Uri};

fn respond(status: StatusCode, mime: &str, csp: Option<&str>, body: Vec<u8>) -> Response<Vec<u8>> {
    let mut r = Response::builder().status(status).header("content-type", mime).header("cache-control", "no-cache");
    if let Some(csp) = csp {
        r = r.header("content-security-policy", csp);
    }
    r.body(body).expect("respuesta")
}
pub fn missing() -> Response<Vec<u8>> {
    respond(StatusCode::NOT_FOUND, "text/plain", None, b"No encontrado".into())
}

fn read(uri: &Uri) -> Result<(String, Vec<u8>)> {
    let rel = percent_decode_str(uri.path().trim_start_matches('/')).decode_utf8()?.into_owned();
    let v = core::vault()?;
    let oid = uri.query().and_then(|q| q.split('&').find_map(|p| p.strip_prefix("oid=")));
    let bytes = match oid {
        Some(oid) => git::read_bytes_at(&v.root, oid, &rel)?.context("no está en esa versión")?,
        None => std::fs::read(v.abs(&rel)?)?,
    };
    Ok((rel, bytes))
}
/// Un SVG o un HTML del cuaderno es contenido: que no pueda ejecutar nada.
const INERT: &str = "default-src 'none'; style-src 'unsafe-inline'; img-src data:; media-src 'self'; sandbox";

pub fn vault(request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    match read(request.uri()) {
        // El visor de PDF del sistema no anda dentro de un sandbox, y un PDF no corre acá.
        Ok((rel, bytes)) => respond(StatusCode::OK, mime_for(&rel), (mime_for(&rel) != "application/pdf").then_some(INERT), bytes),
        Err(_) => missing(), // sin filtrar rutas
    }
}

const PLUGIN_CSP: &str = "default-src 'none'; script-src geode-plugin: http://geode-plugin.localhost 'unsafe-eval'; style-src 'unsafe-inline'; img-src data:; font-src data:; connect-src 'none'; frame-src 'none'; form-action 'none'; base-uri 'none'";
const PLUGIN_HTML: &str = r#"<!doctype html><html lang="es"><head><meta charset="utf-8"><script src="boot.js"></script></head><body></body></html>"#;
/// Recibe UNA vez el runtime (texto) y lo ejecuta; el runtime atiende `init`.
const PLUGIN_BOOT: &str = "(function () {
  var booted = false;
  window.addEventListener('message', function (ev) {
    var msg = ev.data;
    if (booted || !msg || msg.type !== 'boot' || typeof msg.runtime !== 'string') return;
    booted = true;
    (new Function(msg.runtime))();
  });
})();";

pub fn plugin(request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let ok = |mime, body: &str| respond(StatusCode::OK, mime, Some(PLUGIN_CSP), body.into());
    match request.uri().path() {
        "/sandbox.html" => ok("text/html; charset=utf-8", PLUGIN_HTML),
        "/boot.js" => ok("text/javascript; charset=utf-8", PLUGIN_BOOT),
        _ => missing(),
    }
}
