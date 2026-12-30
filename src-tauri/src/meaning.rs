//! Búsqueda por tema: cada trozo de nota se convierte en un vector con un modelo que corre
//! acá mismo, y buscar es comparar vectores. Nada de lo escrito sale de la computadora; lo
//! único que se baja, una sola vez y si la persona lo activa, es el modelo.
//! El índice va en la carpeta de datos de la app y se puede rehacer: no es parte del cuaderno.

use crate::core::{current, emit, lock};
use crate::fsx::{atomic_write, ms_of};
use crate::i18n::t;
use crate::links::{display_name, is_note_path};
use crate::obsidian::split_frontmatter;
use crate::search::{head, utf16};
use crate::settings;
use crate::vault::Vault;
use anyhow::{Context, Result, anyhow, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use tokenizers::Tokenizer;
use tract_onnx::prelude::*;

/// multilingual-e5-small (MIT) en 8 bits. La revisión y el SHA-256 van fijos: si el archivo
/// cambia, no se usa.
const REVISION: &str = "761b726dd34fb83930e26aab4e9ac3899aa1fa78";
const FILES: [(&str, &str, u64, &str); 2] = [
    ("tokenizer.json", "tokenizer.json", 17_082_730, "0b44a9d7b51c3c62626640cda0e2c2f70fdacdc25bbbd68038369d14ebdf4c39"),
    ("onnx/model_int8.onnx", "model.onnx", 118_054_593, "4d24e2bc01a447951524466ef533e52944bf48509e6552810bcee1a2711cb02c"),
];
const MAX_TOKENS: usize = 256;
/// Letras por trozo: cerca de un par de párrafos.
const CHUNK: usize = 700;
/// Cuánto tiene que destacarse una nota del resto, en desvíos. No hay un parecido mínimo
/// fijo: este modelo da ~0,85 a cualquier par de textos y sólo sirve para ordenar. Medido con
/// 20 notas y 20 búsquedas: así aparece la buscada en 19.
const STANDOUT: f32 = 0.8;
const MAX_HITS: usize = 5;
const RECHECK: Duration = Duration::from_secs(20);
const UNLOAD: Duration = Duration::from_secs(300);

// ── Índice ────────────────────────────────────────────────────────────────────────

/// Un vector en 8 bits: alcanza para comparar ángulos y ocupa la cuarta parte.
#[derive(Clone, PartialEq, Debug)]
struct Vector(Vec<i8>);
impl Vector {
    fn new(v: &[f32]) -> Self {
        let max = v.iter().fold(f32::MIN_POSITIVE, |m, x| m.max(x.abs()));
        Self(v.iter().map(|x| (x / max * 127.0).round() as i8).collect())
    }
    fn cosine(&self, other: &Self) -> f32 {
        let dot = |a: &[i8], b: &[i8]| a.iter().zip(b).map(|(x, y)| i32::from(*x) * i32::from(*y)).sum::<i32>() as f32;
        dot(&self.0, &other.0) / (dot(&self.0, &self.0) * dot(&other.0, &other.0)).sqrt().max(1.0)
    }
}
impl Serialize for Vector {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&STANDARD.encode(self.0.iter().map(|x| *x as u8).collect::<Vec<_>>()))
    }
}
impl<'de> Deserialize<'de> for Vector {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = STANDARD.decode(String::deserialize(d)?).map_err(serde::de::Error::custom)?;
        Ok(Self(raw.into_iter().map(|x| x as i8).collect()))
    }
}

#[derive(Serialize, Deserialize, Default, Debug)]
struct Note {
    /// Fecha y tamaño con los que se leyó.
    stamp: String,
    vectors: Vec<Vector>,
}
#[derive(Serialize, Deserialize, Default, Debug)]
struct Index {
    model: String,
    notes: BTreeMap<String, Note>,
}

#[derive(Serialize, Debug)]
pub struct Hit {
    pub path: String,
    /// Renglón (0-based) donde empieza el trozo, y su largo en UTF-16.
    line: usize,
    length: usize,
    text: String,
    score: f32,
}

/// Trozos de una nota: (renglón, texto). Corta en los títulos y al juntar `CHUNK` letras.
fn chunks(text: &str) -> Vec<(usize, String)> {
    let start = split_frontmatter(text).map_or(0, |(_, end)| end);
    let first = text[..start].matches('\n').count();
    let mut out: Vec<(usize, String)> = vec![];
    let mut open = false;
    for (i, line) in text[start..].split('\n').enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let mut rest = line;
        while !rest.is_empty() {
            let piece = head(rest, CHUNK);
            rest = &rest[piece.len()..];
            match out.last_mut() {
                Some((_, t)) if open && !line.starts_with('#') && t.chars().count() + piece.chars().count() <= CHUNK => {
                    t.push('\n');
                    t.push_str(piece);
                }
                _ => out.push((first + i, piece.to_owned())),
            }
            open = true;
        }
    }
    out
}

impl Index {
    fn file(root: &Path) -> PathBuf {
        let name: String = Sha256::digest(root.display().to_string()).iter().take(12).map(|b| format!("{b:02x}")).collect();
        settings::dir().join("temas").join(name + ".json")
    }
    fn load(root: &Path) -> Self {
        let raw = std::fs::read(Self::file(root)).ok().and_then(|r| serde_json::from_slice::<Self>(&r).ok());
        raw.filter(|i| i.model == REVISION).unwrap_or_else(|| Self { model: REVISION.into(), notes: BTreeMap::new() })
    }
    fn save(&self, root: &Path) -> Result<()> {
        atomic_write(&Self::file(root), serde_json::to_vec(self)?)
    }

    /// Olvida las que ya no están y devuelve las que hay que leer, con su sello.
    fn stale(&mut self, v: &Vault, skip: &[String]) -> Result<Vec<(String, String)>> {
        let mut paths = v.list_files()?;
        paths.retain(|p| is_note_path(p) && !skip.iter().any(|f| p.starts_with(&format!("{f}/"))));
        let here: HashSet<&String> = paths.iter().collect();
        self.notes.retain(|p, _| here.contains(p));
        let stamped = paths.iter().filter_map(|p| {
            let m = std::fs::metadata(v.root.join(p)).ok()?;
            Some((p.clone(), format!("{}:{}", ms_of(m.modified()), m.len())))
        });
        Ok(stamped.filter(|(p, s)| self.notes.get(p).is_none_or(|n| &n.stamp != s)).collect())
    }

    /// Las notas que más se parecen a `query`, con el trozo que mejor responde.
    fn search(&self, v: &Vault, query: &Vector) -> Vec<Hit> {
        let best = |n: &Note| n.vectors.iter().map(|x| x.cosine(query)).enumerate().max_by(|a, b| a.1.total_cmp(&b.1));
        let mut found: Vec<_> = self.notes.iter().filter_map(|(p, n)| best(n).map(|(i, s)| (p, i, s))).collect();
        let n = found.len().max(1) as f32;
        let mean = found.iter().map(|f| f.2).sum::<f32>() / n;
        let spread = (found.iter().map(|f| (f.2 - mean).powi(2)).sum::<f32>() / n).sqrt();
        found.retain(|f| f.2 >= mean + STANDOUT * spread);
        found.sort_by(|a, b| b.2.total_cmp(&a.2));
        found
            .into_iter()
            .take(MAX_HITS)
            .filter_map(|(path, i, score)| {
                let text = v.read_note(path).ok()?;
                let (line, chunk) = chunks(&text).into_iter().nth(i)?;
                let length = utf16(text.split('\n').nth(line)?.trim_end_matches('\r'));
                // Un título solo no cuenta de qué habla: se muestra lo que sigue.
                let body = chunk.split_once('\n').filter(|(h, _)| h.starts_with('#')).map_or(&*chunk, |(_, b)| b);
                Some(Hit { path: path.clone(), line, length, text: head(body, 180).replace('\n', " "), score })
            })
            .collect()
    }
}

/// Lee una nota entera con `embed`.
fn read(v: &Vault, path: &str, stamp: String, embed: &dyn Fn(&str) -> Result<Vector>) -> Result<Note> {
    let text = v.read_note(path)?;
    let title = display_name(path);
    let vectors = chunks(&text).iter().map(|(_, c)| embed(&format!("passage: {title}\n{c}"))).collect::<Result<_>>()?;
    Ok(Note { stamp, vectors })
}

// ── Modelo ────────────────────────────────────────────────────────────────────────

struct Brain {
    tokenizer: Tokenizer,
    model: Arc<TypedRunnableModel>,
    /// Entradas del modelo, en orden.
    inputs: Vec<String>,
    used: Instant,
}
static BRAIN: Mutex<Option<Brain>> = Mutex::new(None);

fn model_dir() -> PathBuf {
    settings::dir().join("modelo-temas")
}
fn downloaded() -> bool {
    FILES.iter().all(|(_, name, size, _)| std::fs::metadata(model_dir().join(name)).is_ok_and(|m| m.len() == *size))
}

impl Brain {
    fn load(dir: &Path) -> Result<Self> {
        let mut tokenizer = Tokenizer::from_file(dir.join("tokenizer.json")).map_err(|e| anyhow!("{e}"))?;
        tokenizer.with_padding(None);
        let cut = tokenizers::TruncationParams { max_length: MAX_TOKENS, ..Default::default() };
        tokenizer.with_truncation(Some(cut)).map_err(|e| anyhow!("{e}"))?;
        // Las medidas que trae anotadas no coinciden con "un texto de largo S": se deducen de nuevo.
        let onnx = tract_onnx::onnx().with_ignore_value_info(true).with_ignore_output_shapes(true);
        let mut model = onnx.model_for_path(dir.join("model.onnx"))?;
        let outlets = model.input_outlets()?.to_vec();
        let inputs = outlets.iter().map(|o| model.node(o.node).name.clone()).collect();
        let len = model.symbols.sym("S");
        for i in 0..outlets.len() {
            model.set_input_fact(i, i64::fact([1.to_dim(), len.to_dim()]).into())?;
        }
        Ok(Self { tokenizer, model: model.into_optimized()?.into_runnable()?, inputs, used: Instant::now() })
    }
    fn embed(&mut self, text: &str) -> Result<Vector> {
        self.used = Instant::now();
        let ids: Vec<i64> = self.tokenizer.encode(text, true).map_err(|e| anyhow!("{e}"))?.get_ids().iter().map(|i| i64::from(*i)).collect();
        let n = ids.len();
        let row = |v: Vec<i64>| -> Result<TValue> { Ok(tract_ndarray::Array2::from_shape_vec((1, n), v)?.into_tensor().into()) };
        let inputs = self.inputs.iter().map(|name| match name.as_str() {
            "input_ids" => row(ids.clone()),
            "attention_mask" => row(vec![1; n]),
            _ => row(vec![0; n]), // token_type_ids
        });
        let out = self.model.run(inputs.collect::<Result<TVec<_>>>()?)?;
        let states = out[0].to_plain_array_view::<f32>()?;
        let mean = states.rows().into_iter().fold(vec![0.0; states.shape()[2]], |mut sum, r| {
            sum.iter_mut().zip(r).for_each(|(s, x)| *s += x);
            sum
        });
        Ok(Vector::new(&mean))
    }
}
/// De a un texto por vez: una búsqueda no espera a que termine de leerse todo.
fn embed(text: &str) -> Result<Vector> {
    let mut brain = lock(&BRAIN);
    if brain.is_none() {
        *brain = Some(Brain::load(&model_dir())?);
    }
    brain.as_mut().unwrap().embed(text)
}

fn download() -> Result<()> {
    std::fs::create_dir_all(model_dir())?;
    let total: u64 = FILES.iter().map(|f| f.2).sum();
    let mut done = 0;
    for (remote, name, size, sha) in FILES {
        let to = model_dir().join(name);
        if std::fs::metadata(&to).is_ok_and(|m| m.len() == size) {
            done += size;
            continue;
        }
        let url = format!("https://huggingface.co/Xenova/multilingual-e5-small/resolve/{REVISION}/{remote}");
        let mut res = crate::net::client(Duration::from_secs(3600))?.get(url).send()?.error_for_status()?;
        let part = model_dir().join(format!("{name}.parte"));
        let mut file = std::fs::File::create(&part)?;
        let (mut hash, mut buf, mut got) = (Sha256::new(), vec![0; 1 << 16], 0);
        loop {
            let n = res.read(&mut buf)?;
            if n == 0 {
                break;
            }
            got += n as u64;
            ensure!(got <= size, "el modelo descargado no es el esperado");
            ensure!(enabled(), "se desactivó");
            hash.update(&buf[..n]);
            file.write_all(&buf[..n])?;
            progress("downloading", done + got, total);
        }
        file.sync_all()?;
        drop(file);
        let found: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if found != sha {
            let _ = std::fs::remove_file(&part);
            return Err(anyhow!("el modelo descargado no es el esperado"));
        }
        std::fs::rename(part, to)?;
        done += size;
    }
    Ok(())
}

// ── En segundo plano ──────────────────────────────────────────────────────────────

struct Status {
    /// Los de `MeaningState` en src/shared/ipc.ts.
    phase: &'static str,
    done: u64,
    total: u64,
    error: Option<String>,
    told: Option<Instant>,
}
static STATUS: Mutex<Status> = Mutex::new(Status { phase: "idle", done: 0, total: 0, error: None, told: None });
static INDEX: Mutex<Option<(PathBuf, Index)>> = Mutex::new(None);
static WAKE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

fn enabled() -> bool {
    settings::load()["meaning"]["enabled"] == true
}
fn paused() -> bool {
    settings::load()["meaning"]["paused"] == true
}
fn skipped(root: &Path) -> Vec<String> {
    settings::strings(&settings::load()["meaning"]["skip"][root.display().to_string()])
}

pub fn state() -> Value {
    let s = lock(&STATUS);
    json!({
        "enabled": enabled(), "paused": paused(), "phase": s.phase, "done": s.done, "total": s.total, "error": s.error,
        "skip": current().map(|r| skipped(&r)).unwrap_or_default(),
    })
}
fn tell(phase: &'static str, done: u64, total: u64, error: Option<String>) {
    {
        let mut s = lock(&STATUS);
        *s = Status { phase, done, total, error, told: Some(Instant::now()) };
    }
    emit("geode:meaning-changed", state());
}
/// Como `tell`, sin inundar a la ventana.
fn progress(phase: &'static str, done: u64, total: u64) {
    let quiet = lock(&STATUS);
    let recent = quiet.phase == phase && quiet.told.is_some_and(|at| at.elapsed() < Duration::from_millis(400));
    drop(quiet);
    if !recent {
        tell(phase, done, total, None);
    }
}
fn wake() {
    *lock(&WAKE.0) = true;
    WAKE.1.notify_all();
}

/// `enabled`, `paused` o las carpetas que no se leen (`skip`).
pub fn configure(change: &Value) -> Result<Value> {
    for key in ["enabled", "paused"] {
        if let Some(on) = change[key].as_bool() {
            settings::set("meaning", key, on.into())?;
        }
    }
    if change["skip"].is_array() {
        let root = current().context("sin cuaderno")?.display().to_string();
        let folders = settings::strings(&change["skip"]);
        settings::update(|s| s["meaning"]["skip"][root] = folders.into())?;
    }
    wake();
    let now = state();
    emit("geode:meaning-changed", &now);
    Ok(now)
}

pub fn search(query: &str) -> Result<Vec<Hit>> {
    let query = query.trim();
    if query.chars().count() < 3 || !enabled() || !downloaded() {
        return Ok(vec![]);
    }
    // Con pocas notas leídas, "la más cercana" sería cualquiera.
    let few = { let s = lock(&STATUS); s.done * 2 < s.total };
    if few {
        return Ok(vec![]);
    }
    let v = crate::core::vault()?;
    let vector = embed(&format!("query: {query}"))?;
    let index = lock(&INDEX);
    Ok(index.as_ref().filter(|(root, _)| *root == v.root).map(|(_, i)| i.search(&v, &vector)).unwrap_or_default())
}

/// Pone al día el índice del cuaderno abierto. `false` si se cortó antes de terminar.
fn catch_up() -> Result<bool> {
    let Some(root) = current() else { return Ok(true) };
    let v = Vault::open(&root)?;
    if lock(&INDEX).as_ref().is_none_or(|(r, _)| *r != root) {
        let fresh = Index::load(&root);
        *lock(&INDEX) = Some((root.clone(), fresh));
    }
    // Sólo este hilo cambia el índice; el candado se suelta mientras se lee cada nota.
    let with = |f: &mut dyn FnMut(&mut Index)| lock(&INDEX).as_mut().into_iter().for_each(|(_, i)| f(i));
    let (mut todo, mut known) = (Ok(vec![]), 0);
    with(&mut |i| {
        let before = i.notes.len();
        todo = i.stale(&v, &skipped(&root));
        known = i.notes.len();
        if known != before {
            let _ = i.save(&root);
        }
    });
    let todo = todo?;
    if todo.is_empty() {
        return Ok(true);
    }
    // Una nota que cambió ya estaba contada: se lee de nuevo sin aviso.
    let fresh = lock(&INDEX).as_ref().map_or(0, |(_, i)| todo.iter().filter(|(p, _)| !i.notes.contains_key(p)).count());
    let total = (known + fresh) as u64;
    let mut done = known as u64;
    let mut saved = Instant::now();
    for (path, stamp) in todo {
        // También en pausa: así se sabe cuánto falta.
        if fresh > 0 {
            progress("reading", done, total);
        }
        if !enabled() || paused() || current().as_ref() != Some(&root) {
            with(&mut |i| drop(i.save(&root)));
            return Ok(false);
        }
        let note = read(&v, &path, stamp.clone(), &embed).unwrap_or_else(|e| {
            eprintln!("[temas] no se pudo leer {path}: {e}");
            Note { stamp, vectors: vec![] } // se reintenta cuando cambie
        });
        with(&mut |i| {
            done += u64::from(!i.notes.contains_key(&path));
            i.notes.insert(path.clone(), Note { stamp: note.stamp.clone(), vectors: note.vectors.clone() });
        });
        if saved.elapsed() > Duration::from_secs(30) {
            with(&mut |i| drop(i.save(&root)));
            saved = Instant::now();
        }
    }
    let mut result = Ok(());
    with(&mut |i| result = i.save(&root));
    result.map(|()| true)
}

pub fn watch() {
    loop {
        let mut wait = RECHECK;
        if !enabled() {
            if lock(&STATUS).phase != "idle" {
                tell("idle", 0, 0, None);
            }
            *lock(&BRAIN) = None;
            *lock(&INDEX) = None;
        } else {
            let step = || -> Result<bool> {
                if !downloaded() {
                    tell("downloading", 0, 1, None);
                    download().map_err(|e| {
                        eprintln!("[temas] {e}");
                        anyhow!(t("No se pudo bajar lo que hace falta. Revisá tu conexión."))
                    })?;
                }
                catch_up()
            };
            match step() {
                Ok(true) if lock(&STATUS).phase != "ready" => tell("ready", 0, 0, None),
                Ok(_) => {}
                Err(_) if !enabled() => wait = Duration::ZERO,
                Err(e) => {
                    eprintln!("[temas] {e}");
                    tell("error", 0, 0, Some(e.to_string()));
                    wait = Duration::from_secs(120);
                }
            }
            let mut brain = lock(&BRAIN);
            if brain.as_ref().is_some_and(|b| b.used.elapsed() > UNLOAD) {
                *brain = None;
            }
        }
        let woken = lock(&WAKE.0);
        let (mut woken, _) = WAKE.1.wait_timeout_while(woken, wait, |w| !*w).unwrap_or_else(|e| e.into_inner());
        *woken = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cuenta letras: alcanza para que lo parecido quede cerca.
    fn fake(text: &str) -> Result<Vector> {
        let mut v = [0.0; 26];
        for c in text.to_lowercase().bytes().filter(u8::is_ascii_lowercase) {
            v[(c - b'a') as usize] += 1.0;
        }
        Ok(Vector::new(&v))
    }

    #[test]
    fn notes_are_split_indexed_and_found() {
        let text = format!("---\na: 1\n---\n# Uno\nhola\n\nchau\n## Dos\n{}", "ñ".repeat(CHUNK + 5));
        let parts = chunks(&text);
        assert_eq!(parts[0], (3, "# Uno\nhola\nchau".into()));
        assert_eq!((parts[1].0, parts[1].1.as_str()), (7, "## Dos"));
        assert_eq!((parts[2].0, parts[3].0, parts[3].1.chars().count()), (8, 8, 5));

        let dir = tempfile::tempdir().unwrap();
        for (name, text) in [("zz.md", "zzz zz z"), ("ab.md", "# T\nabab ab"), ("no/ab.md", "ab")] {
            let to = dir.path().join(name);
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::write(to, text).unwrap();
        }
        let v = Vault::open(dir.path()).unwrap();
        let mut index = Index::default();
        for (path, stamp) in index.stale(&v, &["no".into()]).unwrap() {
            let note = read(&v, &path, stamp, &fake).unwrap();
            index.notes.insert(path, note);
        }
        assert_eq!(index.notes.len(), 2);
        assert!(index.stale(&v, &["no".into()]).unwrap().is_empty());
        let back: Index = serde_json::from_str(&serde_json::to_string(&index).unwrap()).unwrap();
        assert_eq!(back.notes["ab.md"].vectors, index.notes["ab.md"].vectors);
        let hits = back.search(&v, &fake("abab ab ab").unwrap());
        assert_eq!(hits.len(), 1, "la otra no se destaca");
        assert_eq!((hits[0].path.as_str(), hits[0].text.as_str()), ("ab.md", "abab ab"));
        std::fs::remove_file(dir.path().join("zz.md")).unwrap();
        assert!(index.stale(&v, &["no".into()]).unwrap().is_empty() && index.notes.len() == 1);
    }

    /// Con el modelo de verdad: `GEODE_MODELO` es su carpeta.
    #[test]
    #[ignore = "necesita el modelo"]
    fn the_model_understands() {
        let dir = PathBuf::from(std::env::var_os("GEODE_MODELO").unwrap());
        let start = Instant::now();
        let mut brain = Brain::load(&dir).unwrap();
        println!("carga {:?}", start.elapsed());
        let notes = [
            "Tarifas\nA los clientes de siempre les cobro un 10 % menos si pagan el año por adelantado.",
            "Receta de pan\nMezclar la harina con el agua y dejar levar dos horas.",
            "Inicio con Vega\nQuieren rehacer la tienda para que comprar lleve menos pasos.",
            "Viaje a Lisboa\nVuelo el martes, hotel cerca del río.",
            "Médico\nTurno con la dentista el jueves a las diez.",
        ];
        let vectors: Vec<_> = notes.iter().map(|n| brain.embed(&format!("passage: {n}")).unwrap()).collect();
        println!("lectura {:?}", start.elapsed());
        // Acierta casi siempre, no siempre: se pide la mayoría.
        let mut right = 0;
        for (query, want) in [("descuento", 0), ("rebaja por pago anticipado", 0), ("cocina", 1), ("ecommerce", 2), ("vacaciones", 3), ("salud", 4), ("discount for customers", 0)] {
            let q = brain.embed(&format!("query: {query}")).unwrap();
            let scores: Vec<_> = vectors.iter().map(|v| v.cosine(&q)).collect();
            println!("{query}: {scores:.3?}");
            let best = (0..notes.len()).max_by(|a, b| scores[*a].total_cmp(&scores[*b])).unwrap();
            right += usize::from(best == want);
        }
        assert!(right >= 5, "{right} de 7");
    }
}
