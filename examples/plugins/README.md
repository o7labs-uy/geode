# Plugins de ejemplo

Los cuatro primeros están en Ajustes → **Plugins** para instalar con un clic.
Para los demás: **Abrir carpeta**, copiá la carpeta ahí y activalo en la lista.

La guía completa para autores (API, manifiesto, empaquetar librerías, buenas
prácticas) está en [`docs/PLUGINS.md`](../../docs/PLUGINS.md).

| Ejemplo | Muestra |
|---|---|
| `calendario/` | **Panel** React con los colores de Geode que lee el cuaderno y crea notas. |
| `meta-diaria/` | Eventos de la nota abierta, ítem de **barra de estado** y `ctx.storage`. |
| `citas/` | **Selector rápido** y escritura en el cursor. |
| `barras-de-progreso/` | **Bloque de código propio** (` ```progreso `) que dibuja barras en SVG, y un comando para insertarlo. |
| `hola-mundo-async/` | Comando con la API async, un **panel** React dentro del iframe, un ítem de **barra de estado** que se actualiza y suscripción a `note:open`. |
| `hola-mundo/` | El mínimo: un comando que inserta un saludo. |

Todos corren **aislados** (iframe sandbox, sin red ni acceso a tus archivos
fuera de lo que expone `ctx`).
