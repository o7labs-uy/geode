//! Adjuntos del cuaderno (espejo de src/shared/attachments.ts).

pub const ATTACHMENTS_DIR: &str = "adjuntos";
/// Evita que un pegado accidental llene el historial.
pub const MAX_ATTACHMENT_BYTES: usize = 25 * 1024 * 1024;

/// Extensión en minúsculas ("" si no tiene).
pub fn ext_of(path: &str) -> String {
    let base = path.rsplit('/').next().unwrap_or_default();
    base.rfind('.').filter(|i| *i > 0).map(|i| base[i + 1..].to_lowercase()).unwrap_or_default()
}
pub fn is_image_path(path: &str) -> bool {
    matches!(ext_of(path).as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "avif")
}
pub fn is_attachment_path(path: &str) -> bool {
    mime_for(path) != "application/octet-stream"
}
pub fn mime_for(path: &str) -> &'static str {
    match ext_of(path).as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "avif" => "image/avif",
        "pdf" => "application/pdf",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "ogg" => "audio/ogg",
        "flac" => "audio/flac",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        _ => "application/octet-stream",
    }
}

/// Destino de un enlace Markdown relativo a la nota, o `None` si es externo o se sale.
pub fn resolve_relative_src(note: &str, src: &str) -> Option<String> {
    static EXTERNAL: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)^(?:[a-z][a-z0-9+.-]*:|//|#)").unwrap());
    if EXTERNAL.is_match(src) {
        return None;
    }
    let raw = src.split(['?', '#']).next()?;
    let decoded = percent_encoding::percent_decode_str(raw).decode_utf8().ok()?;
    let mut out: Vec<&str> = if decoded.starts_with('/') { vec![] } else { note.split('/').collect() };
    if !decoded.starts_with('/') {
        out.pop();
    }
    for seg in decoded.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                out.pop()?;
            }
            s => out.push(s),
        }
    }
    (!out.is_empty()).then(|| out.join("/"))
}
