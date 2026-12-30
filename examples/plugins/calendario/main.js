// Calendario: un mes a la derecha; cada día abre su nota en la carpeta Diario.
// Muestra un panel propio con React, lectura del cuaderno y creación de notas.

const React = require('react')
const h = React.createElement

const CARPETA = 'Diario'
const PLANTILLA = 'Plantillas/Diario.md'
const idioma = document.documentElement.lang || 'es'
const T = idioma === 'en'
  ? { titulo: 'Calendar', comando: 'Show or hide the calendar', antes: 'Previous month', despues: 'Next month', hoy: 'Today', conNota: 'has a note', error: 'Could not open that day' }
  : { titulo: 'Calendario', comando: 'Mostrar u ocultar el calendario', antes: 'Mes anterior', despues: 'Mes siguiente', hoy: 'Hoy', conNota: 'tiene nota', error: 'No se pudo abrir ese día' }

const dos = (n) => String(n).padStart(2, '0')
const clave = (d) => `${d.getFullYear()}-${dos(d.getMonth() + 1)}-${dos(d.getDate())}`

const CSS = `
  .cal { padding: 8px 10px; }
  .cal-cab { display: flex; align-items: center; gap: 4px; margin-bottom: 6px; }
  .cal-cab b { flex: 1; font-weight: 600; }
  .cal-cab b::first-letter { text-transform: uppercase; }
  .cal button { font: inherit; color: var(--text); background: none; border: 0; border-radius: 6px; cursor: pointer; }
  .cal button:hover { background: var(--border); }
  .cal button:focus-visible { outline: 2px solid var(--accent); outline-offset: -2px; }
  .cal-cab button { min-width: 26px; height: 26px; color: var(--muted); }
  .cal-mes { display: grid; grid-template-columns: repeat(7, 1fr); text-align: center; }
  .cal-mes span { color: var(--muted); font-size: 11px; padding: 2px 0; }
  .cal-mes button { position: relative; height: 28px; padding: 0; font-variant-numeric: tabular-nums; }
  .cal-mes .con::after { content: ''; position: absolute; left: 50%; bottom: 3px; width: 4px; height: 4px; margin-left: -2px; border-radius: 50%; background: var(--accent); }
  .cal-mes .hoy { box-shadow: inset 0 0 0 1px var(--accent); }
`

/** Fechas (AAAA-MM-DD) que ya tienen nota. */
async function diasConNota(ctx) {
  const carpeta = (await ctx.vault.tree()).find((n) => n.isDir && n.name === CARPETA)
  return new Set(((carpeta && carpeta.children) || []).map((n) => n.name.replace(/\.md$/, '')))
}

async function abrir(ctx, dia) {
  const titulo = clave(dia)
  const ruta = `${CARPETA}/${titulo}.md`
  if (!(await ctx.vault.exists(ruta))) {
    let texto = `# ${titulo}\n\n`
    if (await ctx.vault.exists(PLANTILLA)) {
      const valores = { fecha: titulo, date: titulo, titulo, 'título': titulo, title: titulo }
      texto = (await ctx.vault.readNote(PLANTILLA)).replace(/\{\{\s*([\p{L}]+)\s*\}\}/gu, (m, v) => valores[v.toLowerCase()] || m)
    }
    await ctx.vault.createNote(ruta, texto)
  }
  await ctx.openNote(ruta)
}

module.exports = {
  id: 'calendario',
  name: 'Calendario',
  activate(ctx) {
    function Calendario() {
      const [mes, setMes] = React.useState(() => new Date(new Date().getFullYear(), new Date().getMonth(), 1))
      const [conNota, setConNota] = React.useState(new Set())
      React.useEffect(() => {
        const leer = () => diasConNota(ctx).then(setConNota, () => {})
        leer()
        const subs = ['note:open', 'vault:switch'].map((e) => ctx.events.on(e, leer))
        return () => subs.forEach((s) => s.dispose())
      }, [])

      const mover = (n) => setMes(new Date(mes.getFullYear(), mes.getMonth() + n, 1))
      const hoy = clave(new Date())
      const huecos = (mes.getDay() + 6) % 7 // la semana empieza en lunes
      const cuantos = new Date(mes.getFullYear(), mes.getMonth() + 1, 0).getDate()
      const inicial = new Intl.DateTimeFormat(idioma, { weekday: 'narrow' })
      const largo = new Intl.DateTimeFormat(idioma, { dateStyle: 'full' })
      return h('div', { className: 'cal' },
        h('style', null, CSS),
        h('div', { className: 'cal-cab' },
          h('b', { 'aria-live': 'polite' }, mes.toLocaleDateString(idioma, { month: 'long', year: 'numeric' })),
          h('button', { onClick: () => setMes(new Date(new Date().getFullYear(), new Date().getMonth(), 1)) }, T.hoy),
          h('button', { onClick: () => mover(-1), 'aria-label': T.antes, title: T.antes }, '‹'),
          h('button', { onClick: () => mover(1), 'aria-label': T.despues, title: T.despues }, '›')
        ),
        h('div', { className: 'cal-mes' },
          [1, 2, 3, 4, 5, 6, 7].map((d) => h('span', { key: `s${d}`, 'aria-hidden': true }, inicial.format(new Date(2024, 0, d)))),
          Array.from({ length: huecos }, (_, i) => h('i', { key: `h${i}` })),
          Array.from({ length: cuantos }, (_, i) => {
            const dia = new Date(mes.getFullYear(), mes.getMonth(), i + 1)
            const con = conNota.has(clave(dia))
            return h('button', {
              key: i,
              className: `${con ? 'con' : ''} ${clave(dia) === hoy ? 'hoy' : ''}`,
              'aria-label': largo.format(dia) + (con ? `, ${T.conNota}` : ''),
              'aria-current': clave(dia) === hoy ? 'date' : undefined,
              onClick: () => abrir(ctx, dia).catch((e) => ctx.notify(e.message || T.error))
            }, i + 1)
          })
        )
      )
    }

    const panel = ctx.panels.register({ id: 'calendario.panel', title: T.titulo, icon: 'Calendar', Component: Calendario })
    const cmd = ctx.commands.register({
      id: 'calendario.mostrar',
      title: T.comando,
      category: T.titulo,
      run: () => ctx.panels.toggle('calendario.panel')
    })
    ctx.panels.toggle('calendario.panel') // arranca a la vista
    return () => {
      cmd.dispose()
      panel.dispose()
    }
  }
}
