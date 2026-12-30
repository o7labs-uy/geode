//! Sesiones, archivos y ajustes en disco. Cada sesión es un `<ms>.jsonl` al que solo se le
//! agregan líneas: si la app se cierra de golpe, lo transcripto ya está guardado.
//! El audio nunca se guarda.

use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Entry {
    Start { at: i64, app: String },
    /// `me`: lo dijo el micrófono; si no, salió de la aplicación.
    Segment { at: i64, me: bool, text: String },
    End { at: i64 },
    /// Dónde quedó el archivo Markdown. Puede haberse movido después.
    Saved { path: String },
}

#[derive(Serialize)]
pub struct Summary {
    pub id: i64,
    pub app: String,
    pub end: i64,
    pub preview: String,
}

fn path(dir: &Path, id: i64) -> PathBuf {
    dir.join(format!("{id}.jsonl"))
}

pub fn append(dir: &Path, id: i64, entry: &Entry) -> anyhow::Result<()> {
    let line = serde_json::to_string(entry)? + "\n";
    let mut options = std::fs::OpenOptions::new();
    // Solo Start crea el archivo: lo que llega tarde no revive una sesión borrada.
    options.append(true).create(matches!(entry, Entry::Start { .. }));
    options.open(path(dir, id))?.write_all(line.as_bytes())?;
    Ok(())
}

pub fn read(dir: &Path, id: i64) -> anyhow::Result<Vec<Entry>> {
    // Una línea cortada por un cierre abrupto, o de una versión anterior, no invalida el resto.
    let raw = std::fs::read(path(dir, id))?;
    let mut entries: Vec<Entry> = String::from_utf8_lossy(&raw)
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    // Los dos canales llegan intercalados según cuándo se cerró cada frase.
    entries.sort_by_key(|e| match e {
        Entry::Start { .. } => (0, 0),
        Entry::Segment { at, .. } => (1, *at),
        Entry::End { at } => (2, *at),
        Entry::Saved { .. } => (3, 0),
    });
    Ok(entries)
}

// ponytail: lee todos los archivos en cada listado; índice aparte si hay miles.
pub fn list(dir: &Path) -> anyhow::Result<Vec<Summary>> {
    let mut all = vec![];
    for file in std::fs::read_dir(dir)?.flatten() {
        let Some(id) = file
            .path()
            .file_stem()
            .and_then(|s| s.to_str()?.parse::<i64>().ok())
        else {
            continue;
        };
        let (mut name, mut end, mut preview) = (String::new(), id, String::new());
        for entry in read(dir, id)? {
            match entry {
                Entry::Start { app, .. } => name = app,
                Entry::Segment { at, text, .. } => {
                    end = end.max(at);
                    if preview.is_empty() {
                        preview = text.chars().take(90).collect();
                    }
                }
                Entry::End { at } => end = at,
                Entry::Saved { .. } => {}
            }
        }
        all.push(Summary { id, app: name, end, preview });
    }
    all.sort_by_key(|s| -s.id);
    Ok(all)
}

pub fn delete(dir: &Path, id: i64) -> anyhow::Result<()> {
    Ok(std::fs::remove_file(path(dir, id))?)
}

/// `ms-teams.exe` → `Teams`, `WhatsApp.Root.exe` → `WhatsApp`. La interfaz hace lo mismo en `appName`.
fn display_name(app: &str) -> String {
    let base = match app.len().checked_sub(4).and_then(|i| app.split_at_checked(i)) {
        Some((base, ext)) if ext.eq_ignore_ascii_case(".exe") => base,
        _ => app,
    };
    let base = base.strip_prefix("ms-").unwrap_or(base);
    let base = base.strip_suffix(".Root").unwrap_or(base);
    let mut chars = base.chars();
    chars.next().map_or(String::new(), |c| c.to_uppercase().chain(chars).collect())
}

fn local(ms: i64, format: &str) -> String {
    let utc = chrono::DateTime::from_timestamp_millis(ms).unwrap_or_default();
    utc.with_timezone(&chrono::Local).format(format).to_string()
}

/// Nombre (sin extensión) y contenido del archivo. `None` si nadie habló.
fn markdown(entries: &[Entry]) -> Option<(String, String)> {
    let (mut app, mut start, mut end) = (String::new(), 0, 0);
    let mut lines = String::new();
    for entry in entries {
        match entry {
            Entry::Start { at, app: name } => (app, start) = (display_name(name), *at),
            Entry::Segment { at, me, text } => {
                end = end.max(*at);
                let who = if *me { "Yo" } else { &app };
                let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                lines += &format!("\n**{} {who}:** {text}\n", local(*at, "%H:%M"));
            }
            Entry::End { at } => end = *at,
            Entry::Saved { .. } => {}
        }
    }
    if lines.is_empty() {
        return None;
    }
    let minutes = ((end - start + 30_000) / 60_000).max(1);
    let content = format!(
        "---\nfecha: {}\naplicación: {}\nduración: {minutes} min\n---\n{lines}",
        local(start, "%Y-%m-%d %H:%M"),
        serde_json::Value::from(app.as_str()), // entre comillas: un nombre raro no rompe el YAML
    );
    let safe = |c: char| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '-' } else { c };
    let name = format!("{} {app}", local(start, "%Y-%m-%d %H.%M"));
    Some((name.chars().map(safe).collect(), content))
}

/// Guarda la sesión como Markdown en `folder`. El `.md` aparece recién cuando está
/// completo y nunca pisa uno existente.
pub fn export(dir: &Path, id: i64, folder: &Path) -> anyhow::Result<PathBuf> {
    let (name, content) = markdown(&read(dir, id)?)
        .ok_or_else(|| anyhow::anyhow!("La sesión no tiene texto"))?;
    std::fs::create_dir_all(folder)?;
    let tmp = folder.join(format!(".eco-{id}.tmp"));
    let written = std::fs::File::create(&tmp).and_then(|mut f| {
        f.write_all(content.as_bytes())?;
        f.sync_all()
    });
    // ponytail: mirar y después renombrar deja una ventana mínima si otro programa crea el
    // mismo nombre justo ahí; hard_link la cierra, pero no anda en Google Drive ni en exFAT.
    let path = (1..)
        .map(|n| if n == 1 { format!("{name}.md") } else { format!("{name} ({n}).md") })
        .map(|file| folder.join(file))
        .find(|p| !p.exists())
        .unwrap();
    if let Err(e) = written.and_then(|()| std::fs::rename(&tmp, &path)) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    append(dir, id, &Entry::Saved { path: path.to_string_lossy().into_owned() })?;
    Ok(path)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Watched {
    pub name: String,
    /// Solo cuando la app usa el micrófono (una llamada), no con cualquier sonido.
    pub calls_only: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub language: String,
    pub keyterms: Vec<String>,
    pub watched: Vec<Watched>,
    pub auto_capture: bool,
    pub capture_mic: bool,
    /// Dónde van los archivos. Vacía = Documentos/Eco.
    pub folder: String,
    /// La barra va en el borde izquierdo de la pantalla; si no, en el derecho.
    pub left_edge: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: "es".into(),
            keyterms: vec![],
            watched: vec![],
            auto_capture: true,
            capture_mic: true,
            folder: String::new(),
            left_edge: false,
        }
    }
}

impl Settings {
    pub fn load(file: &Path) -> anyhow::Result<Self> {
        match std::fs::read(file) {
            Ok(raw) => Ok(serde_json::from_slice(&raw)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }
    pub fn save(&self, file: &Path) -> anyhow::Result<()> {
        // Escribir y renombrar: un corte a mitad no deja los ajustes rotos.
        let tmp = file.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        Ok(std::fs::rename(tmp, file)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_roundtrip_survives_a_torn_line() {
        let dir = std::env::temp_dir().join(format!("eco-store-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let seg = |at, me, text: &str| Entry::Segment { at, me, text: text.into() };
        append(&dir, 5, &Entry::Start { at: 5, app: "Zoom.exe".into() }).unwrap();
        append(&dir, 5, &seg(20, false, "segundo")).unwrap();
        append(&dir, 5, &seg(10, true, "primero")).unwrap();
        std::fs::OpenOptions::new().append(true).open(path(&dir, 5)).unwrap()
            .write_all(b"{\"t\":\"seg").unwrap();
        let (_, text) = markdown(&read(&dir, 5).unwrap()).unwrap();
        assert!(text.find("Yo:** primero").unwrap() < text.find("Zoom:** segundo").unwrap());
        assert_eq!(list(&dir).unwrap()[0].preview, "primero");
        delete(&dir, 5).unwrap();
        assert!(append(&dir, 5, &Entry::End { at: 30 }).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn display_names() {
        let names = ["WhatsApp.Root.exe", "ms-teams.exe", "chrome.EXE", "Micrófono"].map(display_name);
        assert_eq!(names, ["WhatsApp", "Teams", "Chrome", "Micrófono"]);
    }

    #[test]
    fn export_writes_whole_files_and_never_overwrites() {
        let dir = std::env::temp_dir().join(format!("eco-export-{}", std::process::id()));
        let out = dir.join("no existe/todavía");
        std::fs::create_dir_all(&dir).unwrap();
        let start = 1_798_484_700_000;
        append(&dir, start, &Entry::Start { at: start, app: "ms-teams.exe".into() }).unwrap();
        assert!(export(&dir, start, &out).is_err()); // nadie habló
        append(&dir, start, &Entry::Segment { at: start, me: true, text: "hola\nqué tal".into() }).unwrap();
        append(&dir, start, &Entry::End { at: start + 360_000 }).unwrap();
        let first = export(&dir, start, &out).unwrap();
        std::fs::write(&first, "editado").unwrap();
        let second = export(&dir, start, &out).unwrap();
        assert_eq!(std::fs::read_to_string(&first).unwrap(), "editado");
        let name = |p: &Path| p.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name(&first).ends_with(" Teams.md") && name(&second).ends_with(" Teams (2).md"));
        let text = std::fs::read_to_string(&second).unwrap();
        assert!(text.starts_with("---\nfecha: 20") && text.contains("duración: 6 min\n---\n\n**"));
        assert!(text.ends_with(" Yo:** hola qué tal\n"));
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 2); // sin temporales
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn settings_from_the_agent_version_still_load() {
        let file = std::env::temp_dir().join(format!("eco-ajustes-{}.json", std::process::id()));
        std::fs::write(&file, r#"{"language":"pt","engine":"claude","mcp_json":"{}"}"#).unwrap();
        assert_eq!(Settings::load(&file).unwrap().language, "pt");
        std::fs::remove_file(file).unwrap();
    }
}
