# 261230-rew: volver atrás una nota, una sección o un fragmento

- `shared/rewind.ts` (puro): bloques con el lexer de marked; una sección va de su título al siguiente del mismo nivel o superior. `NoteTimeline` sigue cada parte versión por versión alineando bloques; si un título cambió de nombre lo reconoce por parecido y, si duda, corta (`lost`) y se ofrece la nota entera.
- `GitService.noteVersions`: versiones de la línea actual con su texto (IPC `geode:git-note-versions`). Se leen todas a memoria: 100 versiones entre 300 commits, unos 0,5 s.
- `Rewind.tsx`: reloj al pasar el mouse, comparación con cinta de tiempo y aviso con Deshacer. El editor queda montado e inerte para conservar Ctrl+Z.
- Antes de aplicar se guarda una instantánea de seguridad, sin IA (`snapshotPending` en `App.tsx`, compartida con "Volver aquí").

Límites: el historial de una nota empieza en su último cambio de nombre o carpeta (igual que `noteHistory`). Un párrafo borrado se recupera desde su sección o la nota entera; no hay marca en el lugar donde estaba.
