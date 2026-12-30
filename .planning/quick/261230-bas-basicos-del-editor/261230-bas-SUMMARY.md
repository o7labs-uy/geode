# 261230-bas: básicos del editor

- Buscar y reemplazar: `@codemirror/search` en `editor/extensions.ts`.
- Corrector: el de Chromium; `main/index.ts` manda las sugerencias por `geode:spell-context`. El menú propio se dibuja diferido porque, si no, tapa la palabra antes de que Chromium la mire.
- Sesión: `serializeLayout`/`restoreLayout` en `paneTree.ts`, guardada en localStorage por cuaderno.
- Tareas: `shared/tasks.ts` (puro), `TasksPanel.tsx`, casillas en `MarkdownPreview.tsx`.
- Actualizaciones: `main/updater.ts` con `electron-updater`. macOS sólo avisa (la app no está firmada).
- Arreglo: `prune` conserva el id del panel vacío.

Pendiente: el ciclo descarga → instalación sólo se puede probar con un release posterior a este.
