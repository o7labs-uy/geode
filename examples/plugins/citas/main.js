// Citas: elegís una referencia de la nota y se escribe «(Eco, 1977)» donde está el cursor.
// Las referencias se leen de la sección «Referencias» (o «Bibliografía») de la nota abierta,
// una por línea:
//
//   ## Referencias
//   - Eco, U. (1977). Cómo se hace una tesis.

const T = document.documentElement.lang === 'en'
  ? {
      titulo: 'Citations', comando: 'Insert citation', elegir: 'Which reference?', sinFecha: 'n.d.', sinNota: 'Open a note first.',
      vacio: 'Add a “References” heading to the note, with one per line: Eco, U. (1977). How to Write a Thesis.'
    }
  : {
      titulo: 'Citas', comando: 'Insertar cita', elegir: '¿Qué referencia?', sinFecha: 's. f.', sinNota: 'Abrí una nota primero.',
      vacio: 'Agregá a la nota un título «Referencias», con una por línea: Eco, U. (1977). Cómo se hace una tesis.'
    }

/** Referencias de la nota: { cita: '(Eco, 1977)', texto: la línea completa }. */
function referencias(texto) {
  const lineas = texto.split('\n')
  const inicio = lineas.findIndex((l) => /^#{1,6}\s+(referencias|bibliograf[ií]a|references|bibliography)\s*$/i.test(l))
  if (inicio < 0) return []
  const nivel = /^#+/.exec(lineas[inicio])[0].length
  const resto = lineas.slice(inicio + 1)
  const fin = resto.findIndex((l) => { const m = /^(#{1,6})\s/.exec(l); return m && m[1].length <= nivel })
  return resto
    .slice(0, fin < 0 ? undefined : fin)
    .map((l) => l.replace(/^\s*(?:[-*+]|\d+[.)])\s+/, '').trim())
    .filter((l) => l && !l.startsWith('#'))
    .map((l) => {
      const autor = l.split(/[,.(]/)[0].replace(/[*_]/g, '').trim()
      const fecha = /\b(1\d{3}|20\d{2})[a-z]?\b/.exec(l)
      return { cita: `(${autor}, ${fecha ? fecha[0] : T.sinFecha})`, texto: l }
    })
}

module.exports = {
  id: 'citas',
  name: 'Citas',
  referencias,
  activate(ctx) {
    const cmd = ctx.commands.register({
      id: 'citas.insertar',
      title: T.comando,
      category: T.titulo,
      run: async () => {
        const nota = await ctx.activeNote()
        if (!nota) return ctx.notify(T.sinNota)
        const todas = referencias(nota.content)
        if (!todas.length) return ctx.notify(T.vacio)
        const cita = await ctx.ui.pick(todas.map((r) => ({ label: r.cita, detail: r.texto, value: r.cita })), T.elegir)
        if (cita) await ctx.editor.insertAtCursor(cita)
      }
    })
    return () => cmd.dispose()
  }
}
