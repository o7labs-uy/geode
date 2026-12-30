//! Disco: escritura atómica, candado entre procesos y nombres de carpeta.

use crate::i18n::{is_en, t};
use anyhow::{Context, Result, bail};
use std::cell::RefCell;
use std::collections::HashSet;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as i64
}

/// Milisegundos con fracción, igual que `mtimeMs` de Node (el cache de hashes se comparte con Geode).
pub fn ms_of(time: std::io::Result<SystemTime>) -> f64 {
    let d = time.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).unwrap_or_default();
    d.as_secs() as f64 * 1000. + d.subsec_nanos() as f64 / 1e6
}

/// Escribe de forma atómica y durable: temporal en la misma carpeta, fsync y rename.
/// Si el proceso muere a mitad, el original queda intacto.
pub fn atomic_write(path: &Path, content: impl AsRef<[u8]>) -> Result<()> {
    static N: AtomicU64 = AtomicU64::new(0);
    let dir = path.parent().context("ruta sin carpeta")?;
    fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(".geode-tmp-{}-{}-{}", std::process::id(), now_ms(), N.fetch_add(1, Relaxed)));
    let written = fs::File::create(&tmp).and_then(|mut f| {
        f.write_all(content.as_ref())?;
        f.sync_all()
    });
    // En Windows, un antivirus o el editor de otro programa puede tener el archivo tomado un instante.
    let renamed = written.and_then(|()| {
        let mut tries = 0;
        loop {
            match fs::rename(&tmp, path) {
                Err(e) if e.kind() == ErrorKind::PermissionDenied && tries < 10 && !path.is_dir() => {
                    tries += 1;
                    std::thread::sleep(Duration::from_millis(20));
                }
                result => return result,
            }
        }
    });
    if let Err(e) = renamed {
        let _ = fs::remove_file(&tmp);
        return Err(e).with_context(|| path.display().to_string());
    }
    Ok(())
}

// ── Candado por cuaderno (`.geode/write.lock`) ──────────────────────────────
// El mismo archivo y formato que Geode: los dos programas (y el servidor MCP de cada uno)
// pueden tener abierto el mismo cuaderno. Un solo escritor a la vez, sea quien sea.

const STALE_MS: i64 = 2 * 60_000;
const POLL: Duration = Duration::from_millis(25);

thread_local! {
    /// Cuadernos cuyo candado ya sostiene este hilo (reentrancia).
    static HELD: RefCell<HashSet<PathBuf>> = RefCell::default();
}

struct Lock {
    key: PathBuf,
    file: Option<PathBuf>,
}
impl Drop for Lock {
    fn drop(&mut self) {
        HELD.with_borrow_mut(|h| h.remove(&self.key));
        if let Some(f) = &self.file {
            let _ = fs::remove_file(f);
        }
    }
}

#[cfg(windows)]
fn pid_alive(pid: u32) -> bool {
    use windows::Win32::Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, WAIT_TIMEOUT};
    use windows::Win32::System::Threading::*;
    unsafe {
        match OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            Ok(h) => {
                let alive = WaitForSingleObject(h, 0) == WAIT_TIMEOUT;
                let _ = CloseHandle(h);
                alive
            }
            // Acceso denegado = existe pero es de otro usuario.
            Err(e) => e.code() != ERROR_INVALID_PARAMETER.to_hresult(),
        }
    }
}
#[cfg(not(windows))]
fn pid_alive(pid: u32) -> bool {
    // Un número que no entra (o el 0, que sería «mi grupo») no es de ningún proceso.
    let Some(pid) = libc::pid_t::try_from(pid).ok().filter(|p| *p > 0) else { return false };
    // Permiso denegado = existe pero es de otro usuario.
    unsafe { libc::kill(pid, 0) == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM) }
}

/// true si quien lo tomó murió o si es demasiado viejo.
fn is_stale(path: &Path) -> bool {
    let info = fs::read(path).ok().and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok());
    match info {
        Some(info) => {
            info["pid"].as_u64().is_some_and(|p| !pid_alive(p as u32))
                || info["at"].as_i64().is_some_and(|at| now_ms() - at > STALE_MS)
        }
        // Ilegible o a medio escribir: decide la antigüedad del archivo.
        None => fs::metadata(path).is_ok_and(|m| now_ms() as f64 - ms_of(m.modified()) > STALE_MS as f64),
    }
}

/// Corre `f` con el candado de `dir`, esperando hasta 30 s.
pub fn with_lock<T>(dir: &Path, owner: &str, f: impl FnOnce() -> Result<T>) -> Result<T> {
    lock(dir, owner, Duration::from_secs(30), false).and_then(|_guard| f())
}

/// Para lo que escribe el usuario: si el candado está trabado, escribe igual. Nunca se pierde lo tipeado.
pub fn with_lock_or_proceed<T>(dir: &Path, owner: &str, f: impl FnOnce() -> Result<T>) -> Result<T> {
    lock(dir, owner, Duration::from_secs(5), true).and_then(|_guard| f())
}

fn lock(dir: &Path, owner: &str, wait: Duration, proceed: bool) -> Result<Option<Lock>> {
    let key = normalize(dir);
    if HELD.with_borrow(|h| h.contains(&key)) {
        return Ok(None);
    }
    fs::create_dir_all(key.join(".geode"))?;
    let path = key.join(".geode").join("write.lock");
    let deadline = Instant::now() + wait;
    let mut denied = 0;
    let file = loop {
        match fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut f) => {
                let info = serde_json::json!({"pid": std::process::id(), "owner": owner, "at": now_ms()});
                let _ = f.write_all(info.to_string().as_bytes());
                break Some(path);
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                if is_stale(&path) {
                    let _ = fs::remove_file(&path);
                    continue;
                }
            }
            // En Windows, abrir un candado que otro está borrando justo ahora da acceso denegado.
            Err(e) if e.kind() == ErrorKind::PermissionDenied && denied < 20 => denied += 1,
            Err(e) => return Err(e.into()),
        }
        if Instant::now() > deadline {
            if proceed {
                break None;
            }
            bail!(t("El cuaderno está ocupado por otra operación; probá de nuevo en unos segundos"));
        }
        std::thread::sleep(POLL);
    };
    HELD.with_borrow_mut(|h| h.insert(key.clone()));
    Ok(Some(Lock { key, file }))
}

// ── Rutas ───────────────────────────────────────────────────────────────────

/// Resuelve `.` y `..` sin tocar el disco (como `path.resolve`).
pub fn normalize(path: &Path) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.into());
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if !matches!(out.components().next_back(), Some(Component::RootDir | Component::Prefix(_)) | None) {
                    out.pop();
                }
            }
            c => out.push(c),
        }
    }
    out
}

/// Ruta absoluta de `rel` dentro de `root`. `None` si se escapa: ningún archivo de afuera
/// del cuaderno se lee ni se escribe, venga la ruta de la interfaz, de una IA o de un commit.
pub fn inside(root: &Path, rel: &str) -> Option<PathBuf> {
    let full = normalize(&root.join(rel));
    full.starts_with(root).then_some(full)
}

/// Ruta relativa con `/`.
pub fn relative(root: &Path, abs: &Path) -> String {
    let rel = abs.strip_prefix(root).unwrap_or(abs);
    rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
}

/// ¿Son el mismo archivo? Incluye rutas que solo difieren en mayúsculas, si el disco no las distingue.
pub fn same_path(a: &Path, b: &Path) -> bool {
    let (a, b) = (normalize(a), normalize(b));
    a == b || (a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase() && ignores_case(&a, &b))
}

#[cfg(windows)]
fn ignores_case(_: &Path, _: &Path) -> bool {
    true
}

/// macOS no suele distinguir mayúsculas, pero depende del disco: se compara el archivo real,
/// así «nota.md» nunca pisa a otra «Nota.md».
#[cfg(unix)]
fn ignores_case(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let id = |p: &Path| fs::symlink_metadata(p).ok().map(|m| (m.dev(), m.ino()));
    id(a).is_some_and(|x| id(b) == Some(x))
}

// ── Nombres ─────────────────────────────────────────────────────────────────

/// Nombre de carpeta válido en Windows. Ante cualquier entrada inservible devuelve "Cuaderno".
pub fn sanitize_vault_name(raw: &str) -> String {
    let clean: String = raw.chars().map(|c| if r#"<>:"/\|?*"#.contains(c) || c < ' ' { ' ' } else { c }).collect();
    let name: String = clean.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(100).collect();
    let name = name.trim_end_matches(['.', ' ']).trim();
    let stem = name.split('.').next().unwrap_or_default().to_lowercase();
    let numbered = |p: &str| stem.strip_prefix(p).is_some_and(|n| n.len() == 1 && ('1'..='9').contains(&n.chars().next().unwrap()));
    let reserved = ["con", "prn", "aux", "nul"].contains(&stem.as_str()) || numbered("com") || numbered("lpt");
    if name.is_empty() || reserved { t("Cuaderno") } else { name.into() }
}

/// Nombre de repositorio válido en GitHub: solo `[A-Za-z0-9._-]`, sin `-` ni `.` en los bordes.
pub fn github_repo_slug(raw: &str) -> String {
    use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};
    let mut slug = String::new();
    for c in raw.nfkd().filter(|c| !is_combining_mark(*c)) {
        if c.is_ascii_alphanumeric() || c == '.' || c == '_' {
            slug.push(c);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let edge = ['-', '.'];
    let slug: String = slug.trim_matches(edge).chars().take(100).collect();
    match slug.trim_matches(edge) {
        "" => "cuaderno-geode".into(),
        s => s.into(),
    }
}

/// Contenido fijo de `Bienvenida.md` (nunca se interpola nada en él).
pub fn welcome_note() -> &'static str {
    if is_en() { include_str!("welcome.en.md") } else { include_str!("welcome.es.md") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_always_valid() {
        assert_eq!(sanitize_vault_name("  Mis: notas / 2026?. "), "Mis notas 2026");
        for bad in ["", "???", "CON", "com1.txt", "..."] {
            assert_eq!(sanitize_vault_name(bad), "Cuaderno", "{bad}");
        }
        assert_eq!(sanitize_vault_name("Common"), "Common");
        assert_eq!(github_repo_slug("Mis Notas — Año 2026!"), "Mis-Notas-Ano-2026");
        assert_eq!(github_repo_slug("日本"), "cuaderno-geode");
    }

    #[test]
    fn paths_never_escape() {
        let root = normalize(Path::new(if cfg!(windows) { "C:/a/vault" } else { "/a/vault" }));
        assert!(inside(&root, "x/../y.md").is_some());
        // En Unix «C:/…» es un nombre como cualquier otro: queda adentro.
        for bad in ["../vault2/x", "x/../../y", "/etc/x", if cfg!(windows) { "C:/windows/x" } else { "/windows/x" }] {
            assert!(inside(&root, bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn case_only_twins_are_the_same_file_only_if_the_disk_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("nota.md"), dir.path().join("Nota.md"));
        fs::write(&a, "a").unwrap();
        let one_file = b.exists();
        assert_eq!(same_path(&a, &b), one_file);
        fs::write(&b, "b").unwrap();
        assert_eq!(same_path(&a, &b), one_file);
    }

    #[test]
    fn lock_is_exclusive_reentrant_and_released() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(".geode/write.lock");
        with_lock(dir.path(), "a", || {
            with_lock(dir.path(), "b", || Ok(()))?;
            assert!(file.exists());
            let other = dir.path().to_owned();
            // Otro hilo no entra mientras tanto.
            let free = std::thread::spawn(move || lock(&other, "c", Duration::from_millis(80), false).is_ok());
            assert!(!free.join().unwrap());
            Ok(())
        })
        .unwrap();
        assert!(!file.exists());
        // De un proceso que ya no existe: se rompe.
        fs::write(&file, r#"{"pid":4294967294,"at":99999999999999}"#).unwrap();
        with_lock(dir.path(), "d", || Ok(())).unwrap();
    }
}
