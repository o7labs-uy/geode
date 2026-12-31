# Registro de cambios

Todos los cambios relevantes de Geode se documentan en este archivo.

El formato sigue [Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/) y el proyecto usa [versionado semántico](https://semver.org/lang/es/).

## [Sin publicar]

## [2.1.1] - 2026-12-31

### Agregado
- **Ver qué cambió desde la última versión**: un clic en el contador de líneas de abajo (+3 −12) abre los cambios, nota por nota.
- **Ocultar la barra lateral** para ver notas lado a lado con todo el ancho: con el primer botón de la barra de iconos o con `Ctrl+Shift+B`. Geode recuerda cómo la dejaste.

## [2.1.0] - 2026-12-30

### Agregado
- **Dictar y transcribir llamadas gratis, sin cuenta ni clave**: ahora se transcribe en tu computadora, también sin internet, y el audio no sale de tu equipo. En Ajustes → Inteligencia artificial, «Descargar» baja el modelo una sola vez (488 MB). OpenRouter queda como alternativa. Si ya tenías tu clave cargada, se sigue usando hasta que descargues el modelo.
- **Recuperar un párrafo borrado**: una marca en el margen muestra lo que había ahí y lo trae de vuelta en su lugar, sin tocar el resto.
- **Borrador**: probá otra versión de una nota sin tocar la original, mirá qué cambia y pasá todo o sólo las partes que elijas.
- **Elegir entre dos versiones**: si una nota cambió en dos lugares a la vez, se ven lado a lado y elegís parte por parte.
- **Vistas en tabla**: las notas de una carpeta o de una búsqueda en filas, con sus propiedades y tareas como columnas. Quedan guardadas en la barra lateral.
- **Mapa de enlaces**: el cuaderno entero dibujado, con lo que se conecta con cada nota.
- **Buscar por tema**: encuentra notas aunque no recuerdes las palabras. Es opcional y corre en tu computadora: la primera vez descarga el modelo (135 MB) y después no usa internet.
- **Plugins para instalar con un clic**: Calendario, Meta diaria, Citas y Barras de progreso, en Ajustes → Plugins.
- **Permisos de los plugins**: antes de instalar uno se ve qué puede hacer, y no puede hacer otra cosa. Los hechos para versiones anteriores siguen andando, con un aviso.
- **Conversaciones con el agente que no se pierden**: cada una queda guardada en el cuaderno (`.geode/sesiones`). Al abrir Geode sigue la última; con «+» empezás otra y con el reloj volvés a cualquiera anterior. Eliminar se puede deshacer.
- **El agente recuerda**: puede buscar y releer las conversaciones anteriores de ese cuaderno.
- **Elegir si las conversaciones van a GitHub**: en Ajustes → Respaldo en la nube, por cuaderno y por computadora. Apagado de fábrica. Van en una rama aparte (`geode-sesiones`), sin mezclarse con las versiones de las notas.

### Cambiado
- **Bandeja** y **Cuadernos** pasan a la barra de iconos de la izquierda: Bandeja arriba, junto a Notas, y Cuadernos abajo, sobre Ajustes. Cada una ocupa toda la barra lateral, y el icono de la bandeja muestra cuántos archivos esperan. Dentro de Bandeja, la configuración de la carpeta y los archivos van en secciones separadas que se pliegan. La carpeta de la bandeja ya no se repite en el Explorador.
- Las secciones de la barra lateral arrancan **cerradas**, salvo el Explorador y los archivos de la bandeja. Las que ya abriste o cerraste quedan como las dejaste.
- Las **carpetas** del Explorador arrancan cerradas, y Geode recuerda las que dejaste abiertas en cada cuaderno.
- El diálogo **Nuevo cuaderno** es más prolijo: las tres opciones van en un solo selector y ya no cambia de tamaño al pasar de una a otra. Se cierra con Escape.
- **Diálogos y Ajustes más parejos**: los botones, campos y títulos tienen el mismo tamaño en toda la app, Cancelar mide lo mismo que la acción principal y lo que no se puede usar se ve apagado. En Ajustes, el tema y el idioma son selectores y todo lo que se prende y apaga es un interruptor. «Respaldar en la nube» muestra las dos opciones como botones. Ajustes y todos los diálogos se cierran con Escape.
- **La ayuda la da el agente**: preguntale cómo se hace algo en Geode y te explica los pasos, con tus atajos. Ajustes → Ayuda lo cuenta y tiene el tour de la ventana, que antes era el botón de ayuda.
- Activar, desactivar o quitar un plugin se aplica en el momento, sin reiniciar.
- El botón del **agente** pasa arriba a la derecha, junto al de dividir el panel: abre su panel de ese lado. La barra de iconos de la izquierda queda solo para lo que cambia a la izquierda.
- Los botones de la barra de pestañas quedan siempre a la vista, aunque haya más pestañas de las que entran.

### Corregido
- Los paneles de los plugins instalados se abrían vacíos.

## [2.0.0] - 2026-12-30

Geode pasa de Electron a **Tauri y Rust**. Es la misma app y los mismos cuadernos, y suma la transcripción de llamadas. La versión Electron queda discontinuada, en la rama `electron`.

**Para pasar de la versión 1:** desinstalala primero (tus notas y ajustes no se borran) y después instalá esta. Trae tus cuadernos, ajustes y plugins; hay que volver a conectar GitHub, cargar la clave de OpenRouter y copiar de nuevo el comando de la memoria para IA.

### Agregado
- **Transcribir llamadas** (Windows): una barra en el borde de la pantalla escucha una llamada, una app, el equipo o el micrófono, y deja la transcripción en la bandeja del cuaderno.
- **Nota rápida** y **bandeja del sistema**: cerrar la ventana la esconde; se sale desde el icono, con «Salir».
- **Agente sobre las notas** (Ctrl+Shift+A o el robot de la barra izquierda): busca en lenguaje natural, responde citando las notas y las crea, edita, mueve o archiva si se lo pedís. Funciona con OpenRouter y con las suscripciones a Claude, ChatGPT y Gemini. Cada cambio queda como una versión con autor "Geode (IA)".
- **Mover a otro cuaderno**: clic derecho en una nota o carpeta para llevarla a otro cuaderno, existente o nuevo, con su historial y las imágenes que usa. Un cuaderno nuevo se puede respaldar en GitHub en el mismo paso.
- **Bandeja de entrada**: lo que otros programas dejen en la carpeta "Bandeja" aparece abajo de la barra lateral, junto a Cuadernos; desde ahí se abre la carpeta con un clic. Vos decidís cómo tratar cada archivo: moverlo entero a una carpeta (la IA sugiere el proyecto) o, si es una transcripción, separarlo en una nota por proyecto, con el original guardado una sola vez en "Transcripciones". Lo dudoso no se adivina. La IA no se usa hasta que elegís. En Ajustes → Bandeja se puede activar que se ordene sin preguntar.
- **Volver atrás una parte de la nota**: al pasar el mouse por un título, un párrafo o una lista que cambió, un reloj en el margen muestra sus versiones anteriores y trae la que elijas sin tocar el resto. También con clic derecho y, para la nota entera, desde el reloj de la barra de pestañas. Antes de cambiar algo se guarda una versión de lo actual.
- **Buscar y reemplazar en la nota** (Ctrl+F, o Ctrl+H).
- **Corrector ortográfico** en español (con voseo) e inglés, en Windows: subraya los errores y el clic derecho propone correcciones o agrega la palabra al diccionario. Se apaga en Ajustes → General.
- **Tareas**: las casillas `- [ ]` se marcan con un clic en la vista previa (o Ctrl+clic en el editor), y la sección Tareas de la barra lateral junta las pendientes de todo el cuaderno.
- **Geode reabre lo que tenías abierto**: pestañas, paneles y vistas previas, por cuaderno.
- **Actualizaciones automáticas**: la versión nueva se descarga sola, firmada, y se instala al reiniciar.

### Quitado
- La versión Electron. En macOS y Linux esta versión es experimental: faltan la transcripción de llamadas y el corrector.

### Corregido
- El primer clic en una nota podía perderse justo al abrir un cuaderno sin notas abiertas.
- Los archivos de la bandeja se pueden eliminar desde su propia lista (con el botón o la tecla Supr).
- Eliminar una nota o carpeta guarda antes una versión de lo que tenía sin versionar: un archivo recién llegado ya no se pierde al borrarlo.

## [1.0.1] - 2026-11-03

### Cambiado
- **Nuevo cuaderno sin cuenta**: el selector de cuadernos ahora tiene "Nuevo cuaderno…", que crea un cuaderno local versionado sin conectar GitHub. El respaldo en la nube queda como opción en las otras pestañas del diálogo.
- El diálogo "Nuevo cuaderno" muestra la **ubicación** y la ruta final antes de crear; "Cambiar…" solo elige la carpeta y el cuaderno se crea adentro, como subcarpeta con su nombre.
- Al crear un cuaderno (local o respaldado) se abre automáticamente con su nota de bienvenida.
- Los cuadernos creados con respaldo en GitHub ya nacen con su primera versión y se suben enseguida.
- La interfaz habla siempre de "cuadernos" (antes mezclaba "bóveda" y "vault").

### Corregido
- Crear un cuaderno en la raíz de una unidad de Windows (p. ej. `D:\`) fallaba con un falso error de permisos.
- "Crear y abrir" ignoraba la ubicación elegida y siempre creaba el cuaderno en Documentos/Geode.

## [1.0.0] - 2026-11-03

### Agregado
- **Interfaz en inglés**: Ajustes → General → Idioma (o el del sistema). La IA responde en el idioma elegido.
- **Abrir nota por nombre** (Ctrl+O, reasignable): búsqueda difusa, recientes y favoritas primero; crea la nota si no existe.
- **Fórmulas matemáticas** (`$…$` y `$$…$$`) con KaTeX, como plugin integrado que se puede desactivar, con dos botones en la barra de formato (fórmula en el texto y bloque de fórmula).
- La página del proyecto (`site/`) muestra las fórmulas LaTeX, los diagramas Mermaid y la exportación a PDF.
- **Notas al pie** (`[^1]`).
- **Búsqueda por propiedades**: `estado:pendiente`, `cliente:"Acme"`, `fecha:>2026-01-01`, `prioridad:` y negación con `-`.
- **Exportar a PDF** una nota, con el mismo dibujo que la vista previa.
- **Favoritas** por bóveda, en el menú del explorador, la paleta y la barra lateral.
- **Memoria para IA (MCP)**: servidor MCP incluido para que Claude, Cursor u otros asistentes usen la bóveda como memoria (buscar, leer, escribir, editar, agregar e historial). Cada escritura de la IA es una versión con su propio autor; se configura desde Ajustes → Memoria para IA.
- **Organizar con IA**: el servidor MCP suma `move_note` (mover o renombrar notas y carpetas actualizando los enlaces), `archive_note` (archivar en lugar de borrar), `list_tags`, `backlinks` y la búsqueda por `#etiqueta`.
- Candado entre procesos por bóveda (`.geode/write.lock`): la app, los servidores MCP y el sync nunca escriben el repo a la vez.
- **Búsqueda de texto completo** en toda la bóveda (Ctrl+Shift+F), sin tildes ni mayúsculas, con resultados descartables y búsqueda por `#etiqueta`.
- **Enlaces `[[wiki]]`** con autocompletado, enlaces entrantes y actualización automática de enlaces al renombrar o mover notas.
- **Imágenes y adjuntos**: pegar o arrastrar, guardados en la bóveda y versionados.
- **Etiquetas** (anidadas) y **propiedades** editables sin ver YAML.
- **Notas diarias** (Ctrl+Shift+D) y **plantillas**.
- **Tema claro**, además del oscuro.
- **Sync entre computadoras** con resolución de conflictos sin pérdida: si dos computadoras editan lo mismo, se guarda una copia «(versión de la nube)».
- **Barra de formato** y **tablas** (grilla para insertar, Tab entre celdas, editor visual).
- **Importar bóvedas de Obsidian**: carpeta de adjuntos, enlaces Markdown, callouts, `==resaltado==`, `%%comentarios%%` e incrustaciones.
- **Plugins de la comunidad** aislados en iframes (API v2 asíncrona) con **bloques de código propios** en la vista previa.
- **Mermaid** integrado.
- **Dictado por voz** con atajo global (Ctrl+Alt+Espacio) y transcripción con OpenRouter.
- **Atajos de teclado reasignables** en Ajustes → Atajos: el global del dictado, guardar versión, paleta, búsqueda, nota de hoy, nueva nota (Ctrl+N), nueva carpeta (Ctrl+Shift+N), dividir, IA y formato. Si el sistema no deja registrar un atajo global (otra app lo usa), se avisa y se puede elegir otro sin reiniciar.
- **IA con tu suscripción**: además de OpenRouter con tu clave, Geode puede usar Claude, ChatGPT o Gemini a través de su programa oficial (Claude Code, Codex CLI o Gemini CLI) ya instalado y con sesión iniciada.
- **Vista previa en vivo** sincronizada entre paneles.
- Nuevo **logo**: una geoda low poly.
- Tests automáticos con Vitest.
- README, guía de contribución, código de conducta, política de seguridad, plantillas de issues y PRs, e integración continua.

### Cambiado
- El renderer ya no usa `unsafe-eval`: los plugins se sirven desde un protocolo propio con su propia CSP.
- Licencia: el proyecto pasa a publicarse bajo **MPL 2.0**.

### Corregido
- Viajar en el tiempo con notas abiertas que todavía no existían ya no registra errores en la consola.
- Los colores hexadecimales (`#fff`, `#1e1e2e`) ya no se cuentan como etiquetas.
- Las notas con un punto en el nombre («Plan v1.0») se resuelven bien como destino de enlaces.
- Los enlaces entrantes se actualizan después de renombrar.
- Dependencias actualizadas por avisos de seguridad.

## [0.8.1]

### Agregado
- Arrastrar y soltar notas entre carpetas del explorador.
- **Onboarding guiado**: «Crear mi primer cuaderno» y recorrido inicial.
- **Modo Avanzado** (opcional): ramas, grafo de versiones y operaciones de git visibles para quien las quiera.
- Explorador y gestión de archivos: crear, renombrar, mover y borrar con instantánea de seguridad.
- Activar y desactivar plugins integrados; IA opcional en guardados automáticos (solo si hay cambios).

## [0.6.0]

### Agregado
- **Línea de tiempo** y viaje en el tiempo de toda la bóveda, con «Volver aquí» no destructivo.
- Respaldo en la nube en un repositorio privado de GitHub (inicio de sesión por código de dispositivo).

## [0.5.0]

### Agregado
- Plugins externos independientes (carga desde la carpeta de plugins).

## [0.4.0]

### Agregado
- **Sistema de plugins** (API v1): comandos, paneles, barra de estado y eventos.

## [0.3.1]

### Agregado
- Grafo de versiones más legible e ícono de la app.
- Empaquetado con instalador.

## [0.3.0]

### Agregado
- Editor estable, diferencias por versión, modo vista previa y ramas manuales.

## [0.2.0]

### Agregado
- Mejoras de la primera versión local.

## [0.1.0]

### Agregado
- Primera versión: notas Markdown locales con versionado automático sobre isomorphic-git.

[Sin publicar]: https://github.com/o7labs-uy/geode/compare/v2.1.1...HEAD
[2.1.1]: https://github.com/o7labs-uy/geode/compare/v2.1.0...v2.1.1
[2.1.0]: https://github.com/o7labs-uy/geode/compare/v2.0.0...v2.1.0
[2.0.0]: https://github.com/o7labs-uy/geode/compare/v1.0.1...v2.0.0
[1.0.1]: https://github.com/chewax/geode/compare/v1.0.0...v1.0.1
[1.0.0]: https://github.com/chewax/geode/compare/v0.8.0...v1.0.0
[0.8.1]: https://github.com/chewax/geode/compare/v0.6.0...v0.8.0
[0.6.0]: https://github.com/chewax/geode/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/chewax/geode/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/chewax/geode/compare/v0.3.1...v0.4.0
[0.3.1]: https://github.com/chewax/geode/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/chewax/geode/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/chewax/geode/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/chewax/geode/releases/tag/v0.1.0
