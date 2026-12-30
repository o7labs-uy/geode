const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);

let state = { sessions: [], settings: { watched: [] } };
let apps = []; // con audio abierto ahora
let installed = []; // aplicaciones del menú Inicio
let opened = false; // se ve la barra; si no, solo la línea del borde
let view = null; // "sources", "session", "sessions", "note" o "settings"
let current = null; // id de la sesión a la vista
let inside = false; // el mouse está sobre Eco (o sobre el borde, si está escondida)
let stopping = false;
const interim = {}; // { [me]: texto } de la sesión en vivo

// Todo el contenido entra por textContent: lo transcripto nunca se interpreta como HTML.
function el(tag, props = {}, ...children) {
  const node = Object.assign(document.createElement(tag), props);
  node.append(...children);
  return node;
}
function icon(name) {
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.append(document.createElementNS(ns, "use"));
  svg.firstChild.setAttribute("href", `icons.svg#${name}`);
  return svg;
}
// El icono de la aplicación; mientras carga, o si no tiene, uno de línea.
const icons = new Map(); // nombre → url, o la promesa mientras carga
const ownIcons = { "Micrófono": "mic", "Todo el equipo": "monitor" };
function appIcon(name, fallback = "volume-2") {
  const node = icon(ownIcons[name] ?? fallback);
  if (ownIcons[name]) return node;
  const image = (src) => el("img", { src, alt: "" });
  const key = name.toLowerCase();
  if (typeof icons.get(key) === "string") return image(icons.get(key));
  if (!icons.has(key)) icons.set(key, invoke("app_icon", { name }).then((png) => {
    const url = png.byteLength ? URL.createObjectURL(new Blob([png], { type: "image/png" })) : "";
    if (url) icons.set(key, url);
    else icons.delete(key); // quizá la próxima vez esté abierta
    return url;
  }).catch((e) => { icons.delete(key); console.error(e); }));
  icons.get(key).then((url) => url && node.replaceWith(image(url)));
  return node;
}
// Igual que `display_name` en store.rs.
const appName = (n) => n.replace(/\.exe$/i, "").replace(/^ms-/, "").replace(/\.Root$/, "").replace(/^./u, (c) => c.toUpperCase());
const same = (a, b) => a.toLowerCase() === b.toLowerCase(); // Windows no distingue mayúsculas
const label = (n) => installed.find((a) => same(a.name, n))?.label ?? appName(n);
const hour = (ms) => new Date(ms).toLocaleTimeString("es", { hour: "2-digit", minute: "2-digit", hourCycle: "h23" });
function day(ms) {
  const date = new Date(ms), today = new Date();
  const days = Math.round((new Date(today).setHours(0, 0, 0, 0) - new Date(date).setHours(0, 0, 0, 0)) / 864e5);
  if (days < 2) return days < 1 ? "Hoy" : "Ayer";
  const year = date.getFullYear() === today.getFullYear() ? {} : { year: "numeric" };
  const text = date.toLocaleDateString("es", { weekday: "long", day: "numeric", month: "long", ...year });
  return text[0].toUpperCase() + text.slice(1);
}
const session = (id) => state.sessions.find((s) => s.id === id);
const baseName = (path) => path.split(/[\\/]/).filter(Boolean).pop() ?? path;

// ── Avisos ──
let toastTimer;
function toast(message, ms, warn = false) {
  clearTimeout(toastTimer);
  $("toast").firstElementChild.textContent = message;
  $("toast").className = warn ? "side warn" : "side";
  $("toast").hidden = !message;
  if (message) toastTimer = setTimeout(() => toast(""), ms);
  else if (!inside) hide();
}
// Un error se tiene que ver aunque la barra esté escondida.
function problem(message) {
  if (message) setOpen(true);
  toast(message, 12000, true);
}
$("toast").lastElementChild.onclick = () => toast("");
const call = (cmd, args) => invoke(cmd, args).catch((e) => { problem(String(e)); throw e; });
// Handlers de botones: el error ya se mostró.
const run = (fn) => (e) => { e?.preventDefault?.(); Promise.resolve(fn(e)).catch(console.error); };
const on = (id, event, fn) => $(id).addEventListener(event, run(fn));

// ── Abrir y esconder ──
let timer;
function setOpen(value) {
  clearTimeout(timer);
  if (opened === value) return;
  opened = value;
  document.body.classList.toggle("open", opened);
  if (opened) {
    drawBar();
    pollApps().catch(console.error);
  } else show(null);
  sendZone();
}
/// Se esconde sola, salvo que haya un panel para leer o un aviso.
function hide(ms = 400) {
  clearTimeout(timer);
  timer = setTimeout(() => {
    if (!inside && (!view || view === "sources") && $("toast").hidden) setOpen(false);
  }, ms);
}
function onMouse(now) {
  inside = now;
  clearTimeout(timer);
  if (!opened) { if (inside) timer = setTimeout(() => setOpen(true), 120); } // rozar el borde no alcanza
  else if (!inside) hide();
}
// Rust deja pasar los clics fuera de estas zonas. Se miden sin la animación de la barra.
let sent;
function sendZone() {
  const box = (n) => [n.offsetLeft, n.offsetTop, n.offsetWidth, n.offsetHeight];
  const left = document.body.classList.contains("left"), width = innerWidth;
  let rects;
  if (opened) {
    rects = [$("sources"), $("drawer"), $("toast")].filter((n) => !n.hidden).map(box);
    const [, y, , h] = box($("bar")); // hasta el borde, y hasta el panel de al lado
    rects.push([left ? 0 : width - 72, y, 72, h]);
  } else rects = [[left ? 0 : width - 14, innerHeight / 2 - 100, 14, 200]];
  const zone = { rects, open: opened };
  if (JSON.stringify(zone) === sent) return;
  sent = JSON.stringify(zone);
  invoke("set_zone", { zone }).catch(console.error);
}
const resized = new ResizeObserver(sendZone);
for (const id of ["bar", "sources", "drawer", "toast"]) resized.observe($(id));
addEventListener("resize", sendZone);
addEventListener("blur", () => { if (opened && !inside) hide(); });

function show(next, id = null) {
  const moved = view !== next || current !== id;
  view = next;
  current = id;
  const drawer = ["session", "sessions", "note", "settings"].includes(view);
  document.body.classList.toggle("busy", !!view);
  $("sources").hidden = view !== "sources";
  $("drawer").hidden = !drawer;
  for (const v of ["session", "sessions", "note", "settings"]) $(`view-${v}`).hidden = view !== v;
  $("back").hidden = $("copy").hidden = view !== "session";
  if (view === "sources") drawSources();
  if (view === "settings") drawSettings();
  if (view === "note") { drawNote(); $("note-text").focus(); }
  if (view === "sessions") { if (moved) $("query").value = ""; drawSessions(); }
  drawBar();
  sendZone();
  if (!view && !inside) hide();
  if (view !== "session") return;
  if (moved) { sure(false); $("transcript").replaceChildren(); }
  return drawSession().then(() => { if (moved) $("scroll").scrollTop = state.active?.id === id ? $("scroll").scrollHeight : 0; });
}
const toggle = (name) => show(view === name ? null : name);
const toggleText = () => (view === "session" || view === "sessions" ? show(null)
  : state.active ? show("session", state.active.id) : show("sessions"));

// ── La barra ──
const best = () => apps.find((a) => a.mic) ?? apps.find((a) => a.playing);
function sources() {
  return [
    ...apps.map((a) => ({ name: a.name, pid: a.pid, title: appName(a.name), icon: a.mic ? "phone" : "volume-2",
      note: a.mic ? "en llamada" : a.playing ? "sonando" : "" })),
    { name: "Micrófono", pid: null, title: "Solo mi micrófono", icon: "mic", note: "" },
    { name: "Todo el equipo", pid: 0, title: "Todo el equipo", icon: "monitor", note: "" },
  ];
}
async function start(source) {
  toast("");
  show(null);
  await call("start", { name: source.name, pid: source.pid });
}
async function stop() {
  stopping = true;
  show(null);
  drawBar();
  await call("stop").catch((e) => { stopping = false; drawBar(); throw e; });
}
const mute = () => call("mute_mic", { muted: !state.active.mic_muted });

function clock() {
  const s = Math.max(0, Math.floor((Date.now() - state.active.id) / 1000));
  const two = (n) => String(n).padStart(2, "0");
  return (s >= 3600 ? `${Math.floor(s / 3600)}:` : "") + `${two(Math.floor(s / 60) % 60)}:${two(s % 60)}`;
}
function drawBar() {
  const a = state.active;
  document.body.classList.toggle("live", !!a);
  document.body.classList.toggle("left", !!state.settings.left_edge);
  for (const id of ["now", "stop"]) $(id).hidden = !a;
  $("mic").hidden = !a?.mic;
  $("listen").hidden = $("more").hidden = !!a;
  if (a) {
    $("clock").textContent = clock();
    $("stop").disabled = stopping;
    $("stop").ariaLabel = stopping ? "Guardando" : "Terminar y guardar";
    $("mic").className = a.mic_muted ? "off" : "";
    $("mic").ariaLabel = a.mic_muted ? "Activar mi micrófono" : "Silenciar mi micrófono";
    $("mic").replaceChildren(icon(a.mic_muted ? "mic-off" : "mic"));
  } else {
    const app = best();
    $("listen").ariaLabel = app ? `Escuchar ${appName(app.name)}` : "Escuchar mi micrófono";
    $("listen").replaceChildren(appIcon(app?.name ?? "Micrófono", app?.mic ? "phone" : "volume-2"));
  }
  $("more").ariaPressed = view === "sources";
  $("text").ariaPressed = view === "session" || view === "sessions";
  $("note").ariaPressed = view === "note";
  $("open-settings").ariaPressed = view === "settings";
}
setInterval(() => { if (opened && state.active) $("clock").textContent = clock(); }, 1000);

function drawSources() {
  $("sources").replaceChildren(el("p", { className: "hint" }, "¿Qué escucho?"), ...sources().map((s) =>
    el("button", { onclick: run(() => start(s)) }, appIcon(s.name, s.icon), el("span", { className: "cut" }, s.title), el("span", { className: "hint" }, s.note))));
}
async function pollApps() {
  if (!opened) return;
  const next = await invoke("list_apps");
  if (JSON.stringify(next) === JSON.stringify(apps)) return; // no redibujar bajo el mouse
  apps = next;
  drawBar();
  if (view === "sources") drawSources();
  if (view === "settings") drawAddable();
}

// ── Transcripciones ──
const plain = (t) => t.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
function drawSessions() {
  $("title").textContent = "Transcripciones";
  $("sub").textContent = "";
  const words = plain($("query").value).split(/\s+/);
  const found = state.sessions.filter((s) => {
    const text = plain(`${appName(s.app)} ${s.preview} ${day(s.id)} ${hour(s.id)}`);
    return words.every((w) => text.includes(w));
  });
  const nodes = [];
  let last;
  for (const s of found) {
    if (day(s.id) !== last) nodes.push(el("p", {}, last = day(s.id)));
    const live = state.active?.id === s.id;
    nodes.push(el("button", { className: "session", onclick: run(() => show("session", s.id)) }, appIcon(s.app),
      el("div", {}, el("div", {}, el("span", { className: "cut" }, appName(s.app)), el("time", { className: live ? "now" : "" }, live ? "en curso" : hour(s.id))),
        el("p", { className: "cut" }, s.preview || (live ? "Esperando que alguien hable" : "Sin texto")))));
  }
  if (!nodes.length) nodes.push(el("p", {}, state.sessions.length ? "No hay resultados." : "Acá van a quedar las transcripciones, agrupadas por día."));
  $("sessions").replaceChildren(...nodes);
}

function line(me, at, text) {
  return el("div", { className: me ? "line me" : "line" },
    el("div", {}, el("strong", { className: "cut" }, me ? "Yo" : appName(session(current)?.app ?? "")), el("time", {}, hour(at))), el("p", {}, text));
}
const nearBottom = () => { const s = $("scroll"); return s.scrollHeight - s.scrollTop - s.clientHeight < 80; };
const toBottom = () => { $("scroll").scrollTop = $("scroll").scrollHeight; };
function drawInterim() {
  $("interim").replaceChildren(...(state.active?.id === current
    ? [false, true].filter((me) => interim[me]).map((me) => line(me, Date.now(), interim[me])) : []));
}
async function drawSession() {
  const s = session(current);
  if (!s) return show("sessions"); // se borró, o terminó sin que nadie hablara
  const live = state.active?.id === s.id;
  const entries = await call("get_session", { id: s.id });
  if (view !== "session" || s.id !== current) return; // cambió mientras cargaba
  const follow = live && nearBottom();
  $("title").textContent = appName(s.app);
  $("sub").textContent = live ? "En curso" : `${day(s.id)}, ${hour(s.id)} a ${hour(s.end)}`;
  $("sub").classList.toggle("now", live);
  $("delete").hidden = live;
  const segments = entries.filter((e) => e.t === "segment");
  $("transcript").replaceChildren(...(segments.length ? segments.map((e) => line(e.me, e.at, e.text))
    : [el("p", { className: "hint" }, live ? "Esperando que alguien hable." : "En esta sesión no se dijo nada.")]));
  const path = entries.findLast((e) => e.t === "saved")?.path;
  $("file").replaceChildren(...(live ? ["Se guarda sola al terminar"]
    : path ? [el("button", { title: path, onclick: run(() => call("open_file", { id: s.id })) }, icon("file-text"), el("span", { className: "cut" }, baseName(path)))]
    : segments.length ? [el("button", { onclick: run(() => call("export_session", { id: s.id })) }, icon("save"), "Guardar archivo")] : []));
  drawInterim();
  if (follow) toBottom();
}
function drawCopy(done = false) {
  $("copy").classList.toggle("done", done);
  $("copy").title = done ? "Copiada" : "Copiar transcripción (Ctrl+Shift+C)";
  $("copy").replaceChildren(icon(done ? "captions" : "copy"));
}
async function copy() {
  if (view !== "session" || !session(current)) return;
  const name = appName(session(current).app);
  const entries = await call("get_session", { id: current });
  const text = entries.filter((e) => e.t === "segment").map((e) => `[${hour(e.at)}] ${e.me ? "Yo" : name}: ${e.text}`).join("\n");
  if (!text) return;
  await navigator.clipboard.writeText(text);
  drawCopy(true);
  setTimeout(drawCopy, 1500);
}
// Borrar pide un segundo clic: un diálogo del sistema no entra en esta ventana.
let sureTimer;
function sure(value) {
  clearTimeout(sureTimer);
  $("delete").classList.toggle("sure", value);
  $("delete").replaceChildren(icon("trash-2"), value ? "¿Borrar para siempre?" : "Borrar");
  $("delete").title = "Se borra de Eco. El archivo ya guardado queda donde está.";
  if (value) sureTimer = setTimeout(() => sure(false), 4000);
}
async function remove() {
  if (!$("delete").classList.contains("sure")) return sure(true);
  sure(false);
  await call("delete_session", { id: current });
}

// ── Nota rápida: va a la bandeja del cuaderno abierto ──
$("note-text").value = localStorage.note ?? ""; // un borrador sobrevive a cerrar la app
function drawNote() {
  $("title").textContent = "Nota rápida";
  $("sub").textContent = state.vault ? `Va a la bandeja de ${state.vault}` : "Abrí un cuaderno en Geode para guardarla";
  $("save-note").disabled = !state.vault || !$("note-text").value.trim();
}
async function saveNote() {
  const text = $("note-text").value;
  if (!text.trim() || $("save-note").disabled) return;
  $("save-note").disabled = true; // un doble Enter no guarda dos
  await call("quick_note", { text }).catch((e) => { drawNote(); throw e; });
  $("note-text").value = localStorage.note = "";
  show(null);
  toast(`Guardada en la bandeja de ${state.vault}`, 2600);
}
$("note-text").addEventListener("input", () => { localStorage.note = $("note-text").value; drawNote(); });
$("note-text").addEventListener("keydown", (e) => { if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) run(saveNote)(e); });
on("view-note", "submit", saveNote);
on("note", "click", () => toggle("note"));
on("open-geode", "click", () => { show(null); return call("open_geode"); });

// ── Ajustes: cada cambio se guarda solo ──
const save = (change) => call("save_settings", { settings: { ...state.settings, ...change } });
function drawSettings() {
  const s = state.settings;
  $("title").textContent = "Ajustes";
  $("sub").textContent = "";
  $("folder").value = $("folder").title = state.folder;
  $("reset-folder").hidden = !s.folder;
  $("auto_capture").checked = s.auto_capture;
  $("capture_mic").checked = s.capture_mic;
  $("language").value = s.language;
  if (document.activeElement !== $("keyterms")) $("keyterms").value = s.keyterms.join("\n");
  $("key").placeholder = state.has_key ? "Pegá otra para cambiarla" : "sk-or-…";
  drawAsr();
  $("version").textContent = `Geode ${state.version}`;
  for (const b of $("edges").children) b.ariaPressed = (b.dataset.left === "true") === s.left_edge;
  const edit = (i, change) => save({ watched: s.watched.flatMap((w, n) => (n !== i ? [w] : change ? [{ ...w, ...change }] : [])) });
  $("watched").replaceChildren(...s.watched.map((w, i) => {
    const quit = el("button", { className: "icon", title: "Quitar", onclick: run(() => edit(i)) }, icon("x"));
    quit.ariaLabel = `Quitar ${label(w.name)}`;
    return el("li", {}, el("span", { className: "cut" }, label(w.name)),
      el("label", { className: "check" }, el("input", { type: "checkbox", checked: w.calls_only, onchange: run((e) => edit(i, { calls_only: e.target.checked })) }), "Solo en llamadas"), quit);
  }));
  drawAddable();
}
/// Con qué se transcribe: en esta computadora o con OpenRouter.
function drawAsr() {
  const a = state.asr, local = a.engine === "local";
  const busy = a.state === "downloading" || a.state === "installing";
  $("engine").value = a.engine;
  $("with-local").hidden = !local;
  $("with-key").hidden = local;
  $("key-state").className = a.ready || busy ? "" : "warn";
  $("key-state").textContent = a.ready ? "Lista para transcribir"
    : !local ? "Falta la API key para transcribir"
    : a.state === "downloading" ? `Descargando: ${a.percent} %`
    : busy ? "Instalando…"
    : a.error ?? "Falta descargar la transcripción";
  $("asr-progress").hidden = !busy;
  if (a.state === "downloading") $("asr-progress").value = a.percent;
  else $("asr-progress").removeAttribute("value"); // sin avance conocido
  $("asr-action").textContent = busy ? "Cancelar" : a.state === "ready" ? "Quitar" : `Descargar (${a.megabytes} MB)`;
}
const asr = (action, value) => call("asr", { action, value });
function drawAddable() {
  const free = (names) => names.filter((n) => !state.settings.watched.some((w) => same(w.name, n)));
  const now = free([...new Set(apps.map((a) => a.name))]);
  const rest = free(installed.map((a) => a.name)).filter((n) => !now.some((o) => same(o, n)));
  const chosen = $("add-app").value;
  $("add-app").replaceChildren(...[["Con audio abierto ahora", now], ["Instaladas", rest]].filter(([, names]) => names.length)
    .map(([title, names]) => el("optgroup", { label: title }, ...names.map((n) => new Option(label(n), n)))));
  if ([...now, ...rest].includes(chosen)) $("add-app").value = chosen;
  $("add").disabled = !now.length && !rest.length;
}
async function toggleSettings() {
  toggle("settings");
  if (view !== "settings" || installed.length) return;
  installed = await call("list_installed"); // tarda un segundo: la pantalla ya se ve
  if (view === "settings") drawSettings();
}
on("choose-folder", "click", async () => {
  const folder = await call("choose_folder");
  if (folder) await save({ folder });
});
on("reset-folder", "click", () => save({ folder: "" }));
for (const id of ["auto_capture", "capture_mic"]) on(id, "change", () => save({ [id]: $(id).checked }));
on("engine", "change", () => asr("set-engine", $("engine").value));
on("asr-action", "click", () => asr({ missing: "download", ready: "remove" }[state.asr.state] ?? "cancel"));
on("language", "change", () => save({ language: $("language").value }));
on("keyterms", "change", () => save({ keyterms: $("keyterms").value.split("\n").map((x) => x.trim()).filter(Boolean) }));
on("add", "click", () => save({ watched: [...state.settings.watched, { name: $("add-app").value, calls_only: true }] }));
for (const b of $("edges").children) b.onclick = run(() => save({ left_edge: b.dataset.left === "true" }));
on("key-form", "submit", async () => {
  if (!$("key").value.trim()) return;
  await call("set_key", { key: $("key").value });
  $("key").value = "";
  toast("");
});

// El tema es el mismo de Geode (theme.ts): las dos ventanas comparten localStorage.
const schemes = { claro: "light", oscuro: "dark", sistema: "light dark" };
function drawTheme() {
  const theme = localStorage["geode.theme"] in schemes ? localStorage["geode.theme"] : "oscuro";
  $("theme").value = theme;
  document.documentElement.style.colorScheme = schemes[theme];
}
drawTheme();
$("theme").addEventListener("change", () => { localStorage["geode.theme"] = $("theme").value; drawTheme(); });
addEventListener("storage", drawTheme);

// ── Botones y atajos ──
on("stop", "click", stop);
on("mic", "click", mute);
on("listen", "click", () => {
  const app = best();
  return start(sources().find((s) => (app ? s.pid === app.pid : s.pid === null)));
});
on("more", "click", () => toggle("sources"));
on("text", "click", toggleText);
on("open-settings", "click", toggleSettings);
on("back", "click", () => show("sessions"));
on("close", "click", () => show(null));
on("copy", "click", copy);
on("delete", "click", remove);
on("open-folder", "click", () => call("open_file", { id: null }));
$("query").addEventListener("input", drawSessions);

const keys = {
  n: () => show("note"), p: () => show("sessions"), ",": toggleSettings, "shift+c": copy,
  "shift+e": () => state.active && !stopping && stop(), "shift+m": () => state.active?.mic && mute(),
};
addEventListener("keydown", (e) => {
  if (e.key === "Escape") return view ? show(null) : setOpen(false);
  const key = (e.shiftKey ? "shift+" : "") + e.key.toLowerCase();
  if ((e.ctrlKey || e.metaKey) && !e.altKey && Object.hasOwn(keys, key)) run(keys[key])(e);
});

// ── Avisos del backend ──
async function refresh() {
  const before = state.active;
  const [next, sessions] = await Promise.all([call("get_state"), call("list_sessions")]);
  state = { ...next, sessions };
  if (before?.id !== state.active?.id) {
    stopping = false;
    interim[true] = interim[false] = "";
    // Si falló, el error ya está a la vista. Escondida no molesta: la línea vuelve al violeta apagado.
    if (before && opened && !$("toast").classList.contains("warn")) {
      toast(session(before.id) ? `Guardada en ${baseName(state.folder)}` : "No se dijo nada, no se guardó", 2600);
    }
  }
  drawBar();
  if (view === "sources" && state.active) show(null);
  if (view === "sessions") drawSessions();
  if (view === "settings") drawSettings();
  if (view === "note") drawNote();
  sendZone();
  if (view === "session") await drawSession();
}
listen("changed", run(refresh));
listen("asr", (e) => { state.asr = e.payload; if (view === "settings") drawAsr(); });
listen("problem", (e) => problem(e.payload));
listen("mouse", (e) => onMouse(e.payload.inside));
listen("open", () => { setOpen(true); $("text").focus(); }); // desde la bandeja o al volver a abrirla
listen("quick-note", () => { setOpen(true); show("note"); });
listen("interim", ({ payload: p }) => {
  interim[p.me] = p.text;
  if (view !== "session" || p.id !== current) return;
  const follow = nearBottom();
  drawInterim();
  if (follow) toBottom();
});
listen("segment", ({ payload: p }) => {
  interim[p.entry.me] = "";
  const s = session(p.id);
  if (s && !s.preview) { s.preview = p.entry.text.slice(0, 90); if (view === "sessions") drawSessions(); }
  if (view === "session" && p.id === current) drawSession().catch(console.error);
});

run(async () => {
  drawCopy();
  show(null);
  await refresh();
  setInterval(() => pollApps().catch(console.error), 3000);
  setOpen(true); // al arrancar se asoma un momento, para saber dónde quedó
  if (state.asr.ready) hide(3000);
  else await toggleSettings();
})();
