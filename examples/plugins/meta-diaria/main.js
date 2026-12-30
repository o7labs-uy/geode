// Meta diaria: cuántas palabras escribiste hoy, en la barra de abajo.
// Muestra eventos de la nota abierta, un ítem de estado y `ctx.storage`.

const T = document.documentElement.lang === 'en'
  ? {
      titulo: 'Daily goal', comando: 'Change the daily goal', elegir: 'How many words a day?',
      va: (n, m) => `${n} of ${m} words`, falta: (n) => `${n} to go today`, listo: 'Goal reached', opcion: (n) => `${n} words`
    }
  : {
      titulo: 'Meta diaria', comando: 'Cambiar la meta diaria', elegir: '¿Cuántas palabras por día?',
      va: (n, m) => `${n} de ${m} palabras`, falta: (n) => `Te faltan ${n} hoy`, listo: 'Llegaste a la meta', opcion: (n) => `${n} palabras`
    }

const hoy = () => new Date().toDateString()
const contar = (texto) => (texto.match(/[\p{L}\p{N}]+/gu) || []).length

module.exports = {
  id: 'meta-diaria',
  name: 'Meta diaria',
  activate(ctx) {
    let estado = { dia: hoy(), escritas: 0, meta: 500 }
    let guardar = 0
    const antes = new Map() // palabras que tenía cada nota la última vez que se vio
    const item = ctx.statusBar.addItem({ id: 'meta-diaria.estado', text: '', icon: 'Target' })

    const mostrar = () => {
      const n = Math.max(0, estado.escritas)
      item.update({ text: T.va(n, estado.meta), tooltip: n >= estado.meta ? T.listo : T.falta(estado.meta - n) })
    }
    const recordar = () => {
      clearTimeout(guardar)
      guardar = setTimeout(() => ctx.storage.set(estado), 1000)
    }

    const listo = ctx.storage.get().then((g) => {
      if (g && g.meta) estado = g.dia === hoy() ? g : { ...estado, meta: g.meta }
      mostrar()
    })
    const abierta = ctx.events.on('note:open', ({ path, content }) => antes.set(path, contar(content)))
    const cambio = ctx.events.on('note:change', async ({ path, content }) => {
      const ahora = contar(content)
      const diferencia = ahora - (antes.has(path) ? antes.get(path) : ahora)
      antes.set(path, ahora)
      await listo
      if (estado.dia !== hoy()) estado = { ...estado, dia: hoy(), escritas: 0 }
      if (!diferencia) return
      estado.escritas += diferencia // lo que se borra también cuenta
      mostrar()
      recordar()
    })
    ctx.activeNote().then((n) => n && !antes.has(n.path) && antes.set(n.path, contar(n.content)))

    const cmd = ctx.commands.register({
      id: 'meta-diaria.cambiar',
      title: T.comando,
      category: T.titulo,
      run: async () => {
        const meta = await ctx.ui.pick([100, 250, 500, 750, 1000, 2000].map((n) => ({ label: T.opcion(n), value: n })), T.elegir)
        if (!meta) return
        estado.meta = meta
        mostrar()
        recordar()
      }
    })
    return () => [abierta, cambio, cmd, item].forEach((d) => d.dispose())
  }
}
