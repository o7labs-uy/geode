//! IA con la suscripción de la persona, a través del CLI oficial de cada proveedor (Claude
//! Code, Codex, Gemini), ya instalado y con la sesión iniciada. Nunca se leen sus
//! credenciales: se ejecuta en una carpeta temporal vacía, con el pedido por stdin.

use crate::ai::Stop;
use crate::i18n::tf;
use crate::net::{Human, human};
use anyhow::{Error, Result};
use regex::Regex;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, LazyLock, Mutex, mpsc};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Engine {
    Claude,
    Codex,
    Gemini,
}
use Engine::*;
pub const ENGINES: [Engine; 3] = [Claude, Codex, Gemini];

impl Engine {
    pub fn parse(id: &str) -> Option<Self> {
        ENGINES.into_iter().find(|e| e.id() == id)
    }
    /// También es el nombre del ejecutable.
    pub fn id(self) -> &'static str {
        match self {
            Claude => "claude",
            Codex => "codex",
            Gemini => "gemini",
        }
    }
    /// Cuenta, programa, cómo se instala y cómo se inicia sesión.
    fn spec(self) -> [&'static str; 4] {
        match self {
            Claude => ["Claude", "Claude Code", "npm install -g @anthropic-ai/claude-code", "claude"],
            Codex => ["ChatGPT", "Codex CLI", "npm install -g @openai/codex", "codex login"],
            Gemini => ["Gemini", "Gemini CLI", "npm install -g @google/gemini-cli", "gemini"],
        }
    }
}

/// Sin espacios ni caracteres del shell: en Windows estos programas corren a través de cmd.
pub fn valid_model(model: &str) -> bool {
    (1..=80).contains(&model.len()) && model.chars().all(|c| c.is_ascii_alphanumeric() || "._-:/[]".contains(c))
}

/// `isolated` apaga las herramientas y los MCP propios del CLI: ahí el texto trae notas
/// enteras y solo debe poder actuar Geode.
fn args(engine: Engine, out: &str, model: Option<&str>, isolated: bool, policy: &str) -> Vec<String> {
    let model: Vec<&str> = model.filter(|m| valid_model(m)).map_or(vec![], |m| vec!["--model", m]);
    let list = match engine {
        Claude => {
            let own = ["--strict-mcp-config", "--setting-sources", "project", "--tools", ""];
            [&["-p", "--output-format", "text"][..], if isolated { &own[..] } else { &[] }, &model].concat()
        }
        Codex => {
            let own = ["--ignore-user-config", "-c", "features.shell_tool=false", "-c", "features.view_image=false", "-c", "web_search=disabled"];
            let tail = ["--color", "never", "--output-last-message", out, "-"];
            [&["exec"][..], &model[..], &["--skip-git-repo-check", "--sandbox", "read-only"], if isolated { &own[..] } else { &[] }, &tail].concat()
        }
        Gemini => {
            let own = ["--policy", policy, "-e", "none"];
            let ask = ["-p", "Seguí las instrucciones del texto recibido y devolvé solo la respuesta pedida."];
            [&model[..], if isolated { &own[..] } else { &[] }, &ask].concat()
        }
    };
    list.into_iter().map(Into::into).collect()
}
const GEMINI_NO_TOOLS: &str = "[[rule]]\ntoolName = \"*\"\ndecision = \"deny\"\npriority = 999\n";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Fail {
    NotInstalled,
    NotLoggedIn,
    Quota,
    Timeout,
    Other,
}
#[derive(Debug)]
struct CliError(Fail);
impl std::fmt::Display for CliError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{:?}", self.0)
    }
}
impl std::error::Error for CliError {}

fn classify(output: &str) -> Fail {
    let is = |re: &str| Regex::new(re).unwrap().is_match(&output.to_lowercase());
    if is("is not recognized as an internal or external command|command not found|no such file or directory") {
        Fail::NotInstalled
    } else if is(r"rate.?limit|usage limit|quota|\b429\b|limit reached|too many requests") {
        Fail::Quota
    } else if is(r"not logged in|log ?in|sign ?in|unauthori[sz]ed|authenticat|credential|\b401\b|invalid api key|oauth") {
        Fail::NotLoggedIn
    } else {
        Fail::Other
    }
}
pub fn human_error(engine: Engine, e: Error) -> Error {
    if e.is::<Human>() {
        return e;
    }
    let [name, program, install, login] = engine.spec();
    let vars = [("name", name), ("program", program), ("install", install), ("login", login)];
    let text = match e.downcast_ref::<CliError>().map_or(Fail::Other, |c| c.0) {
        Fail::NotInstalled => "No encontramos {program} en tu computadora. Instalalo con «{install}» y volvé a probar en Ajustes → IA.",
        Fail::NotLoggedIn => "{program} no tiene una sesión iniciada. Abrí una terminal, ejecutá «{login}» e iniciá sesión con tu cuenta de {name}.",
        Fail::Quota => "Llegaste al límite de uso de tu suscripción de {name}. Probá más tarde o elegí otro motor en Ajustes → IA.",
        Fail::Timeout => "{program} tardó demasiado en responder. Probá de nuevo en un momento.",
        Fail::Other => "{program} no pudo generar la respuesta. Podés escribir el texto a mano o probar otro motor en Ajustes → IA.",
    };
    human(tf(text, &vars))
}

// ── Dónde buscarlos ───────────────────────────────────────────────────────────────

/// El PATH, más las carpetas donde suelen quedar: una app abierta desde el Finder no hereda
/// el de la terminal.
static SEARCH: LazyLock<Vec<PathBuf>> = LazyLock::new(|| {
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    if cfg!(windows) {
        dirs.extend(std::env::var_os("APPDATA").map(|d| Path::new(&d).join("npm")));
    } else {
        let shell = std::env::var("SHELL").unwrap_or_else(|_| if cfg!(target_os = "macos") { "/bin/zsh" } else { "/bin/bash" }.into());
        let mark = "__GEODE_PATH__";
        let print = format!("printf '%s' \"{mark}$PATH{mark}\"");
        if let Ok(done) = execute(Command::new(shell).args(["-ilc", &print]), "", &Stop::after(5)) {
            dirs.extend(done.stdout.split(mark).nth(1).into_iter().flat_map(std::env::split_paths));
        }
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            dirs.extend([".local/bin", ".npm-global/bin", ".bun/bin", ".volta/bin", ".claude/local"].map(|d| home.join(d)));
        }
        dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    }
    let mut seen = HashSet::new();
    dirs.retain(|d| !d.as_os_str().is_empty() && seen.insert(d.clone()));
    dirs
});

/// Con la ruta completa y la extensión, Rust escapa bien los argumentos de un `.cmd`.
fn find(engine: Engine) -> Option<PathBuf> {
    let ends: &[&str] = if cfg!(windows) { &[".exe", ".cmd", ".bat"] } else { &[""] };
    SEARCH.iter().flat_map(|d| ends.iter().map(move |e| d.join(format!("{}{e}", engine.id())))).find(|p| p.is_file())
}

// ── Ejecución ────────────────────────────────────────────────────────────────────

struct Done {
    ok: bool,
    stdout: String,
    stderr: String,
}

fn kill(child: &mut Child) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let pid = child.id().to_string();
        // Con sus subprocesos: el que gasta es node, no el .cmd.
        let _ = Command::new("taskkill").args(["/pid", &pid, "/T", "/F"]).creation_flags(0x0800_0000).output();
    }
    // Directo al sistema: el comando `kill` de algunas distribuciones lee mal un grupo («-123»)
    // y puede mandarle la señal a todos los procesos de la persona.
    #[cfg(unix)]
    unsafe {
        libc::killpg(child.id() as libc::pid_t, libc::SIGTERM);
    }
    let _ = child.kill();
    let _ = child.wait();
}

const MAX_OUTPUT: usize = 2 * 1024 * 1024;

fn execute(command: &mut Command, input: &str, stop: &Stop) -> Result<Done> {
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(command, 0x0800_0000); // sin ventana de consola
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(command, 0);
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|_| CliError(Fail::NotInstalled))?;

    let (mut stdin, input) = (child.stdin.take().unwrap(), input.to_string());
    std::thread::spawn(move || stdin.write_all(input.as_bytes())); // si sale sin leerlo todo, no importa
    let (tx, closed) = mpsc::channel();
    let collect = |mut pipe: Box<dyn Read + Send>| {
        let (out, tx) = (Arc::new(Mutex::new(vec![])), tx.clone());
        let sink = out.clone();
        std::thread::spawn(move || {
            let mut buf = [0; 8192];
            while let Ok(n @ 1..) = pipe.read(&mut buf) {
                let mut sink = sink.lock().unwrap();
                if sink.len() < MAX_OUTPUT {
                    sink.extend_from_slice(&buf[..n]);
                }
            }
            let _ = tx.send(());
        });
        out
    };
    let stdout = collect(Box::new(child.stdout.take().unwrap()));
    let stderr = collect(Box::new(child.stderr.take().unwrap()));

    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if stop.now() {
            kill(&mut child);
            return Err(CliError(Fail::Timeout).into());
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    // Un subproceso huérfano podría retener la salida: no se lo espera para siempre.
    for _ in 0..2 {
        let _ = closed.recv_timeout(Duration::from_secs(3));
    }
    let text = |out: Arc<Mutex<Vec<u8>>>| String::from_utf8_lossy(&out.lock().unwrap()).into_owned();
    Ok(Done { ok: status.success(), stdout: text(stdout), stderr: text(stderr) })
}

fn command(engine: Engine, cwd: &Path) -> Result<Command> {
    let mut c = Command::new(find(engine).ok_or(CliError(Fail::NotInstalled))?);
    let path: OsString = std::env::join_paths(SEARCH.iter()).unwrap_or_default();
    c.current_dir(cwd).env("PATH", path).env("NO_COLOR", "1");
    if std::env::var_os("CI").is_none() {
        c.env("CI", "1");
    }
    Ok(c)
}

fn clean(engine: Engine, raw: &str) -> String {
    static ANSI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x1b\[[0-9;?]*[ -/]*[@-~]").unwrap());
    static NOTICE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?im)^\s*Loaded cached credentials\.?\s*$").unwrap());
    let text = ANSI.replace_all(raw, "").replace('\r', "");
    if engine == Gemini { NOTICE.replace_all(&text, "").trim().into() } else { text.trim().into() }
}

/// Carpeta temporal vacía que se borra sola.
struct Temp(PathBuf);
impl Temp {
    fn new() -> Result<Self> {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("geode-ai-{}-{}-{n}", std::process::id(), crate::fsx::now_ms()));
        std::fs::create_dir(&dir)?;
        Ok(Self(dir))
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn run(engine: Engine, system: &str, user: &str, model: Option<&str>, isolated: bool, stop: &Stop) -> Result<String> {
    let dir = Temp::new()?;
    let (out, policy) = (dir.0.join("respuesta.txt"), dir.0.join("sin-herramientas.toml"));
    if engine == Gemini && isolated {
        std::fs::write(&policy, GEMINI_NO_TOOLS)?;
    }
    let mut c = command(engine, &dir.0)?;
    c.args(args(engine, &out.to_string_lossy(), model, isolated, &policy.to_string_lossy()));
    let input = format!("{}\n\n=== ENTRADA ===\n{user}\n=== FIN DE LA ENTRADA ===", system.trim());
    let done = execute(&mut c, &input, stop)?;
    if !done.ok {
        return Err(CliError(classify(&format!("{}\n{}", done.stderr, done.stdout))).into());
    }
    let raw = if engine == Codex { std::fs::read_to_string(&out).unwrap_or(done.stdout) } else { done.stdout };
    let text = clean(engine, &raw);
    if text.is_empty() { Err(CliError(Fail::Other).into()) } else { Ok(text) }
}

/// Qué programas están instalados, y su versión.
pub fn detect() -> Vec<Value> {
    let one = |engine: Engine| {
        let done = command(engine, &std::env::temp_dir()).and_then(|mut c| execute(c.arg("--version"), "", &Stop::after(15)));
        let out = done.ok().filter(|d| d.ok).map(|d| clean(engine, &d.stdout));
        let version = out.as_ref().map(|o| {
            let re = Regex::new(r"\d+\.\d+(?:\.\d+)?(?:[-+][\w.]+)?").unwrap();
            re.find(o).map_or_else(|| o.lines().next().unwrap_or_default().into(), |m| m.as_str().to_string())
        });
        json!({"engine": engine.id(), "installed": out.is_some(), "version": version.filter(|v| !v.is_empty())})
    };
    std::thread::scope(|s| {
        let all = ENGINES.map(|e| s.spawn(move || one(e)));
        all.into_iter().filter_map(|h| h.join().ok()).collect()
    })
}

pub fn test(engine: Engine, model: Option<&str>) -> Value {
    let [name, program, ..] = engine.spec();
    let ask = "Respondé exactamente con la palabra OK y nada más.";
    match run(engine, ask, "Prueba de conexión desde Geode.", model, false, &Stop::after(120)) {
        Ok(_) => {
            let vars = [("program", program), ("name", name), ("model", model.unwrap_or_default())];
            let text = if model.is_some() {
                "{program} respondió con el modelo {model}. Geode ya puede usar tu suscripción de {name}."
            } else {
                "{program} respondió. Geode ya puede usar tu suscripción de {name}."
            };
            json!({"ok": true, "message": tf(text, &vars)})
        }
        Err(e) => json!({"ok": false, "message": human_error(engine, e).to_string()}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isolated_runs_have_no_tools() {
        let a = |e, m| args(e, "o", m, true, "p").join(" ");
        assert!(a(Claude, None).contains("--strict-mcp-config --setting-sources project --tools "));
        assert!(a(Codex, Some("gpt-5.5")).starts_with("exec --model gpt-5.5 ") && a(Codex, None).contains("features.shell_tool=false"));
        assert!(a(Gemini, None).starts_with("--policy p -e none -p"));
        assert!(!a(Claude, Some("a & calc")).contains("calc")); // un modelo inválido se ignora
        assert!(!args(Claude, "o", None, false, "p").contains(&"--tools".into()));
    }

    #[test]
    fn failures_are_told_apart() {
        assert_eq!(classify("Error: Not logged in. Run /login"), Fail::NotLoggedIn);
        assert_eq!(classify("You've hit your usage limit"), Fail::Quota);
        assert_eq!(classify("boom"), Fail::Other);
        assert_eq!(clean(Gemini, "Loaded cached credentials.\r\n\x1b[1mhola\x1b[0m\n"), "hola");
    }

    #[test]
    fn processes_stream_input_and_can_be_stopped() {
        let shell = |script: &str| {
            let mut c = Command::new(if cfg!(windows) { "powershell" } else { "sh" });
            c.args(if cfg!(windows) { vec!["-NoProfile", "-Command", script] } else { vec!["-c", script] });
            c
        };
        let echo = if cfg!(windows) { "$input" } else { "cat" };
        assert!(execute(&mut shell(echo), "hola", &Stop::after(30)).unwrap().stdout.contains("hola"));
        let start = std::time::Instant::now();
        let slow = execute(&mut shell(if cfg!(windows) { "Start-Sleep 20" } else { "sleep 20" }), "", &Stop::after(1));
        assert!(slow.is_err() && start.elapsed().as_secs() < 10);
    }
}
