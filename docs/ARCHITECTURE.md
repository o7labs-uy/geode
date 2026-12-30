# Arquitectura de Geode

Geode es una app de escritorio hecha con **Tauri 2**: todo lo que toca disco, red o sistema está en **Rust**, y la interfaz es **React** dentro del WebView del sistema. Un cuaderno es una carpeta con notas Markdown y un repositorio git; esa carpeta es la única fuente de verdad.

> Hasta la 1.0.1 Geode fue una app de Electron. Ese código, su documento de arquitectura y sus planes están en la rama [`electron`](https://github.com/o7labs-uy/geode/tree/electron), discontinuada.

## Principios

Deciden los empates cuando hay dudas:

1. **Nunca perder datos.** Entre más simple y más seguro para lo que escribió la persona, gana seguro.
2. **Git es un detalle de implementación.** La interfaz habla de historial, versiones y volver atrás; ramas y commits solo en el Modo Avanzado.
3. **Local primero.** Todo anda sin conexión. La red es para respaldar, nunca un requisito para escribir.
4. **La IA nunca se invoca sola** en lo automático: su costo lo decide y lo ve la persona.

## Las dos mitades

```
Ventana (src/renderer)                      Rust (src-tauri/src)
  App.tsx, paneles, editor
  window.geode  ← bridge.ts ──► ipc.rs ──►  vault · git · github · ai · inbox · plugins…
                ◄── eventos ──  core::emit
```

- El contrato es `src/shared/ipc.ts`: nombres de canal `geode:*` y tipos. `bridge.ts` arma `window.geode`; `ipc.rs` atiende un único comando, reparte por canal y **valida todo lo que llega**.
- Para sumar una función: canal y tipo en `ipc.ts`, línea en `bridge.ts`, rama en `ipc.rs`.
- La ventana corre con una CSP estricta, sin `unsafe-eval`, y no navega afuera: los enlaces se abren en el navegador.

| Archivo | De qué se ocupa |
|---|---|
| `main.rs` | Arranque, ventanas, bandeja del sistema, cierre ordenado |
| `core.rs` | El estado y lo que pasa solo: versiones automáticas, respaldo, cambios de otros programas |
| `vault.rs`, `fsx.rs` | Notas y carpetas; escritura atómica, candado entre procesos y rutas siempre dentro del cuaderno |
| `git.rs`, `github.rs`, `net.rs` | Versiones (libgit2), cuenta de GitHub, subir y traer |
| `links.rs`, `obsidian.rs`, `search.rs` | Enlaces, etiquetas, tareas, propiedades y búsqueda |
| `ai.rs`, `ai_cli.rs`, `agent.rs`, `mcp.rs` | OpenRouter o el programa de tu suscripción, el agente y la [memoria para IA](MCP.md) |
| `inbox.rs`, `spell.rs`, `dictation.rs`, `plugins.rs` | Bandeja, corrector, dictado y [plugins](PLUGINS-ARQUITECTURA.md) |
| `eco/` | La barra que escucha y transcribe |
| `asr.rs` | Transcripción local para el dictado y la barra: descarga del modelo, detector de voz y reconocimiento. El motor (sherpa-onnx) se enlaza estático; por eso `.cargo/config.toml` pide el runtime de C estático en Windows |
| `updates.rs` | Actualizaciones |
| `settings.rs` | `settings.json`, y las claves en el almacén de credenciales del sistema |

## Reglas que no se rompen

- **Los cambios se detectan por contenido**, comparando hashes contra HEAD. Fecha y tamaño pierden una edición del mismo largo hecha en el mismo segundo.
- **Toda escritura de una nota es atómica** (`fsx::atomic_write`: temporal, fsync, rename).
- **Lo que reescribe notas guarda antes una versión**: volver atrás, integrar, borrar, la IA.
- **Un solo escritor a la vez por cuaderno**, también entre procesos: la app y los servidores MCP comparten un candado.

## Actualizaciones

`updates.rs` lee `latest.json` del último release al abrir y cada seis horas, baja la versión nueva, comprueba su firma y avisa en la barra de estado. Se instala cuando la persona lo pide, después de guardar lo pendiente y una versión.

Para publicar una versión:

1. Subí la versión en `package.json` y en `src-tauri/Cargo.toml` (un test comprueba que coincidan).
2. Poné en `CHANGELOG.md` una sección `## [x.y.z]`: son las notas del release.
3. Mergeá a `main`. `.github/workflows/instaladores.yml` arma los tres instaladores y, solo si todos salen bien, publica.

El identificador `uy.o7labs.geode-rs` da nombre a la carpeta de datos: **no se cambia**, o quienes ya usan Geode pierden sus ajustes.

## Fuera de Windows

macOS y Linux son experimentales: se compilan y pasan los tests en CI, pero no se prueban a mano. Falta la escucha de audio de `eco/` y el corrector; exportar a PDF usa el diálogo de impresión.
