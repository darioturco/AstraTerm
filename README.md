# AstraTerm

Terminal de escritorio en Rust para shells y agentes de codigo. **Version 0.5.0**.

Los bloques Unicode del dibujo de Claude se renderizan con geometría de celda,
sin huecos por el espaciado de la fuente. Las pestañas nuevas usan Claude en
modo clásico para mantener el prompt junto a la conversación. Se puede volver
al modo de pantalla completa desactivando **Claude compacto** en Configuración
(`compact_claude = false`). Las preferencias explícitas del entorno de Claude
se respetan; las sesiones ya abiertas conservan su modo actual.
Desarrollo pendiente en [PLAN.md](PLAN.md); cobertura de pruebas en
[VALIDATION.md](VALIDATION.md).

## Usar

Compilar con Rust estable y el linker del sistema:

```sh
cargo test --locked
cargo run --locked
cargo run --locked -- powershell.exe -NoLogo
cargo run --locked -- --cwd /path/to/project -- bash
cargo build --release --locked
```

El ejecutable queda en `target/release/astra-term` (`.exe` en Windows).
En Windows, distribuir también `conpty.dll`, `OpenConsole.exe` y
`CONPTY-LICENSE.txt` de esa misma carpeta. El build los copia desde
`assets/conpty`: motor Microsoft ConPTY 1.25.261109001, licencia MIT,
con origen y hash registrados. Evita errores de cursor del motor antiguo de
Windows 10; no reemplaza componentes del sistema. `tools/update_conpty.py`
permite obtener exactamente los mismos archivos desde el paquete oficial.
Windows requiere MSVC Build Tools para compilar y ConPTY (Windows 10 1809+).
Linux requiere un escritorio X11/Wayland, sus bibliotecas de desarrollo y
EGL/OpenGL. macOS requiere las herramientas de linea de comandos de Xcode.
Cada sistema/arquitectura necesita su propia compilacion. La CI genera artefactos
por plataforma cuando se ejecute en el remoto; todavia no se ejecuto alli.

## Pestanas y agentes

- `+` o **Ctrl+Shift+T**: nueva shell en el directorio inicial de la pestana actual.
- **Ctrl+Shift+P**: elegir shell, Claude Code, Codex, OpenCode o un comando propio.
- **Ctrl+Enter** en el launcher: iniciar. Si falla, conserva el formulario y las pestanas existentes.
- **Ctrl+Tab / Ctrl+Shift+Tab**: siguiente/anterior pestana.
- Menu contextual de pestana: renombrar o cerrar. **Ctrl+Shift+W**: cerrar activa.
- Menú contextual de pestaña finalizada: **Reiniciar / Iniciar / Editar comando…**.
- En macOS, Cmd+T / Cmd+W tambien crean/cierran pestanas.

### Mover pestañas entre ventanas

- Arrastrar una pestaña sobre la barra de otra ventana la inserta donde indica
  la línea azul. Arrastrarla fuera de las ventanas la separa en una ventana nueva.
- **Escape** cancela el arrastre. Soltar sobre el cuerpo de una ventana conserva
  la pestaña en su lugar. Una ventana que queda vacía al trasladar su última
  pestaña se cierra.
- La terminal sigue funcionando: conserva proceso, salida, selección, búsqueda
  y variables de entorno. Mover una pestaña no ejecuta nuevamente su comando.
- **Ventana +** abre otra ventana en la carpeta inicial de la pestaña activa.
  El menú contextual también permite **Separar en otra ventana**.
- Abrir AstraTerm nuevamente, incluso desde el Explorador, crea una ventana
  en la misma instancia del perfil. Solo se juntan ventanas de un mismo perfil.
  Las abiertas con versiones anteriores deben reabrirse con la versión nueva.
- Cerrar una ventana afecta únicamente a sus pestañas. Las otras siguen
  funcionando, incluso al cerrar la primera ventana que se abrió.

Hasta 12 pestañas por ventana y 32 ventanas por perfil. La interacción con el
mouse está comprobada en Windows; Linux/macOS y monitores con distintas escalas
requieren validación adicional.

Una consola recién abierta y sin entrada cierra directamente. Si escribiste,
pegaste texto o iniciaste un agente/comando, se pide confirmación mientras el
proceso siga activo. El cierre de una pestaña y el de toda la ventana tienen
mensajes y botones distintos. **Cancelar** es la opción predeterminada:
**Enter / Escape** cancelan y **Ctrl+Enter** confirma.

El engranaje abre Configuración. Las fuentes se eligen en una lista de las
monoespaciadas instaladas, con búsqueda por nombre y vista previa. En Windows,
**Archivo…** permite cargar TTF, OTF o TTC desde el selector nativo. Normal,
negrita y cursiva se eligen por separado; **Restablecer fuentes** vuelve a las
predeterminadas. **Guardar y aplicar** confirma los cambios. El diagnóstico y
la recuperación de sesiones ilegibles están dentro de Configuración.

Cada pestana tiene PTY, grilla, historial, seleccion y entrada propios. Se limita
el trabajo por frame y las colas para que una salida continua no monopolice la
ventana. El limite configurable es hasta 12 pestanas y 5000 lineas por pestana;
por defecto son 2000 lineas. La grilla visible se limita a 400x200 celdas.

En Windows se prefiere Git Bash cuando está instalado, con `--login -i` para
cargar los perfiles del usuario. Los agentes y comandos directos también pasan
por un Bash de login cuando esa es la consola configurada; así heredan el mismo
PATH y los entornos que inicializan los perfiles, como entornos de desarrollo. Se conserva
la carpeta elegida. El programa y sus argumentos se pasan como datos a un script
fijo, sin interpolarlos. Los shims de Codex/OpenCode usan los lanzadores de Bash;
sin Git Bash se conserva la alternativa CMD. Los perfiles existentes conservan
su elección de consola; se puede cambiar en el engranaje de Configuración.

Los agentes deben estar instalados y disponibles en PATH. No se conecta a
cuentas ni se envian prompts automaticamente. Un PATH redefinido por los ajustes
del propio agente puede reemplazar el heredado: por ejemplo, `%PATH%` dentro del
JSON de Claude no se expande y debe quitarse para heredar las rutas completas.

## Historial de conversaciones

**Historial / Ctrl+Shift+H** abre o pliega el panel izquierdo. Lista conversaciones
locales de Codex, Claude Code y OpenCode con titulo, fecha y modelo registrado.
Permite buscar por titulo, modelo, carpeta o ID, filtrar por agente y mostrar
archivadas. Pasar el mouse sobre el modelo muestra los identificadores encontrados.
**Reabrir** inicia la conversación directamente en una pestaña; si esa sesión
ya está abierta, la enfoca. Si falla el inicio o falta su carpeta, conserva el
comando en el lanzador para corregirlo y volver a intentar.

**Ctrl+Shift+F** abre el panel y enfoca la busqueda; flechas arriba/abajo eligen
un resultado y **Enter** lo reabre directamente. **Escape** vuelve a la terminal.
El boton **x** junto al buscador limpia el filtro. El historial empieza oculto
en cada ventana nueva o restaurada; se recuerda su ancho. El ancho no crece solo al dibujar
los controles; los textos de búsqueda no se guardan.

Se leen `CODEX_HOME` o `~/.codex`, `CLAUDE_CONFIG_DIR` o `~/.claude`, y
`$XDG_DATA_HOME/opencode` o `~/.local/share/opencode`. OpenCode tambien respeta
`OPENCODE_DB`. Las bases SQLite se abren en modo solo lectura. No se copian los
transcripts al perfil de AstraTerm ni se leen archivos de autenticacion.

La lectura ocurre fuera del hilo de interfaz y se actualiza cada 30 segundos
mientras el panel esta abierto, o con **Actualizar**. Se muestran hasta 1000
sesiones por proveedor y se excluyen subagentes conocidos. Para archivos JSONL
grandes se muestrean los primeros y ultimos 256 KiB y se cachean por fecha/tamano;
OpenCode consulta hasta 128 mensajes recientes. La lista de modelos puede ser
parcial. Si el registro no contiene modelo, aparece **Modelo no registrado**.
Los formatos locales pueden cambiar con nuevas versiones de cada agente; el panel
avisa cuando no puede leer una fuente y conserva las otras.
Ante fallas temporales conserva la ultima lectura valida en memoria y lo avisa;
un archivo JSONL en plena reescritura tampoco borra su registro anterior. Un
refresco exitoso reemplaza esos datos, incluyendo conversaciones eliminadas.

La reanudacion usa las opciones documentadas de
[Codex](https://developers.openai.com/codex/cli/reference),
[Claude Code](https://code.claude.com/docs/en/cli-reference) y
[OpenCode](https://opencode.ai/docs/cli/). El modelo historico es informativo:
no se fuerza como override al reanudar.

## Buscar y organizar

- **Ctrl+F**: abrir o cerrar la búsqueda en la salida y el scrollback de la pestaña.
- **Enter / F3**, **Shift+Enter / Shift+F3**: siguiente/anterior coincidencia,
  con resaltado, contador y desplazamiento hasta el resultado. **Aa** distingue
  mayúsculas; Escape cierra la búsqueda y devuelve el foco a la terminal.
- La búsqueda reconoce acentos equivalentes (compuestos o combinados); copiar
  conserva los puntos de código originales. Se muestran hasta 10.000 coincidencias.
- Arrastrar una pestaña o **Alt+Shift+←/→** cambia su orden conservando la activa.
  También hay opciones de mover en su menú contextual. El orden se guarda.
- **•** indica salida sin leer; **·** salida reciente; **!** pide atención.
  Los cierres de procesos, campanas y fin de comando OSC 133 en una pestaña
  inactiva pueden pedir atención en la barra de tareas. Es configurable.
  No se deduce si un agente está pensando a partir de su texto o del silencio;
  el indicador de comando activo requiere que la consola emita OSC 133.

## Teclado, seleccion y pantalla

- Ctrl+C interrumpe; con seleccion activa, copia la seleccion.
- Ctrl+Shift+C / Cmd+C copia únicamente la selección. Sin selección, no cambia
  el portapapeles. Copiar conserva la selección para poder repetirlo.
- Ctrl+V / Ctrl+Shift+V / Cmd+V pega; se respeta bracketed paste cuando el programa lo activa.
- Arrastrar selecciona, con desplazamiento al superar el borde superior/inferior.
  Doble clic selecciona una palabra y triple clic una línea. Shift permite seleccionar
  cuando una TUI captura el mouse. La selección puede recorrer el scrollback.
- Ctrl+Shift+A selecciona toda la salida retenida para copiarla explícitamente.
  El menú contextual ofrece
  copiar, pegar, seleccionar todo y buscar. Shift+Insert también pega.
- Ctrl+clic abre enlaces HTTP/HTTPS de una línea en el navegador.
- Rueda recorre el historial, o se envia a la TUI si esta solicita mouse. Shift lo evita.
- **Page Up / Page Down** recorre el historial en saltos del 70 % de las filas
  visibles, redondeado a filas enteras; se detiene en los extremos. Con Ctrl o
  Alt, las teclas se envían al programa. La pantalla alternativa no tiene historial.
- Flechas con modificadores, Home/End, F1-F12, Alt/Meta y texto de AltGr.
- Composicion IME con preedicion y posicion de candidatos; falta validacion con IME real.

Hay colores ANSI/256/RGB, negrita/cursiva, subrayado, inverse, alternate screen,
consultas basicas VT/OSC y actualizaciones sincronizadas con watchdog de 200 ms.
Los glifos se anclan y recortan por celda. Los acentos se normalizan a NFC solo
para dibujar: copiar conserva el texto original.

El fork MIT local de `vt100` en `vendor/` mantiene ZWJ, modificadores, banderas,
selectores de presentación y teclas emoji como un único grafema de ancho adecuado.
Las celdas limitan cada grafema a 256 bytes. `rustybuzz` compone los glifos y
`ab_glyph` rasteriza sus contornos; las fuentes COLR v0 (incluida Segoe UI Emoji
de esta máquina) permiten emojis de color. La caché está limitada a 256 texturas.
El soporte visual depende de las fuentes instaladas; no se redistribuyen fuentes.
COLR v1/SVG/bitmap no tienen un renderer específico y usan los fallbacks disponibles.
IME: se distingue estar habilitado de estar componiendo; solo la preedición activa
retiene teclas, y el commit se envía una vez. Falta validación manual con un IME
japonés y distintos teclados físicos; las pruebas sintéticas no los reemplazan.

Las PTYs anuncian `TERM=xterm-256color`, `COLORTERM=truecolor` y `CLICOLOR=1`.
El primer proceso se inicia después de medir el panel: recibe sus filas y
columnas reales desde el arranque, sin necesitar maximizar para ajustar el ancho.
Se elimina `NO_COLOR` heredado y `FORCE_COLOR=0` para no desactivar los colores
de los agentes por el entorno desde el que se abrio AstraTerm. El cambio se aplica
a procesos nuevos; una shell que solo imprime texto plano seguira mostrandolo asi.

## Configuracion y sesiones

El **engranaje de la esquina superior derecha** edita fuente, tamano, colores, paleta, shell y limites. Tambien se puede
editar `config.toml` y usar **Recargar archivo**, seguido de **Guardar y aplicar**.
[config.example.toml](config.example.toml) muestra el formato. Se detectan fuentes
monoespaciadas/CJK del sistema cuando estan disponibles; se pueden indicar archivos
TTF/TTC y fallbacks propios. Las fuentes no se redistribuyen con el ejecutable.

Perfil predeterminado:

| Sistema | Carpeta |
| --- | --- |
| Windows | `%APPDATA%/AstraTerm` |
| Linux | `$XDG_CONFIG_HOME/AstraTerm` o `~/.config/AstraTerm` |
| macOS | `~/Library/Application Support/AstraTerm` |

Para un perfil separado: `astra-term --config-dir /path/to/profile`.

Si existe un perfil anterior en `AgentTerm` y todavia no hay uno en `AstraTerm`,
se sigue usando el anterior para conservar configuracion y sesiones.

### Icono e integracion con el Explorador (Windows)

El icono de la ventana y del ejecutable es una estrella con orbita. Los assets
estan incluidos en `assets/`.
La compilacion MSVC requiere el compilador de recursos del Windows SDK (`rc.exe`);
se puede indicar su ruta con la variable `RC`.

Para agregar **Abrir AstraTerm aqui** en carpetas, unidades y el fondo de una
carpeta, ejecutar desde el repo:

```sh
python tools/explorer_menu.py --exe target/release/astra-term.exe
```

Solo modifica el registro del usuario actual, sin elevar. Oculta **Git GUI** y
conserva **Git Bash**. En Windows 11 puede aparecer en **Mostrar mas opciones**.
`python tools/explorer_menu.py --undo` restaura los valores previos de visibilidad
de Git GUI y elimina las entradas de AstraTerm. Si se mueve el ejecutable,
volver a ejecutar el instalador con su nueva ruta.

`session.toml` guarda titulo, directorio inicial, comando/argumentos, pestana
activa y disposicion del panel. El historial empieza oculto en cada ventana
y al crear una pestaña; **Historial** o **Ctrl+Shift+H** lo muestran. Se conserva
el ancho del panel. Se guarda al cambiar la disposicion y antes de cerrar, con reemplazo
atomico y un único guardado coordinado para todas las ventanas del perfil.
El formato 2 conserva la distribución, tamaño, posición y maximizado de cada
ventana; se siguen leyendo los archivos anteriores de formato 1.
Una sesion ilegible se conserva
hasta reemplazarla explicitamente desde la interfaz.

Al reabrir, las ventanas y sus pestañas quedan **sin ejecutar** hasta pulsar Iniciar. Pasar un
comando, `--cwd` o `--no-restore` inicia una disposicion nueva que reemplaza la
anterior al guardarse cuando se inicia la primera instancia. Si ya hay una instancia
del perfil abierta, crea otra ventana y conserva las existentes.
Para recordar un agente, abrirlo con el lanzador: no se deduce
lo que se haya escrito dentro de una shell ni los cambios de directorio internos.

No se guardan salida, conversaciones ni variables de entorno. Se omiten comandos
con flags reconocibles de credenciales (password/token/secret/api-key/authorization).
Otros argumentos posicionales se guardan tal como fueron proporcionados.
Restaurar una pestana no recupera procesos ni conversaciones: resume depende del
agente. Cerrar requiere confirmacion si hay shells activas. Windows termina el
Job Object de la pestana; Unix cierra la PTY y senala el grupo foreground. Los
daemons Unix que se desacoplaron de la terminal quedan fuera de ese alcance.

## Desarrollo y validacion

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked --examples
```

La fixture `examples/compatibility.rs` permite revisar colores, CJK, acentos,
emoji, redibujado y alternate screen. Abrir su ejecutable con Launch.
En Windows, `python tools/windows_smoke.py` (Python 3.11+ y Pillow) prueba teclado,
pestanas, resize, cierre de descendientes y restauracion con un perfil aislado en
`target/ui-smoke`. Solo envia teclas mientras su propia ventana tiene foco.
`python tools/history_smoke.py` prueba busqueda y reapertura con teclado,
devolucion del foco a una shell real y restauracion del panel a 410 puntos,
usando historiales sinteticos de los tres proveedores. Ambos scripts aceptan
`--exe /path/to/astra-term.exe`.

`python tools/multiwindow_smoke.py` prueba arrastre entre ventanas y al escritorio,
Escape, continuidad de la shell, aperturas desde otra ejecución, cierre de la
ventana principal y restauración sin ejecutar procesos. Usa un perfil aislado
y shells CMD; no envía tareas a agentes.

Modulos: `app` coordina pestanas/dialogos; `terminal` administra PTY/parser/I/O;
`app/desktop` coordina ventanas, traslados y guardado; `instance` recibe aperturas
del mismo perfil por un canal local autenticado;
`input` y `mouse` codifican eventos; `view` dibuja y conserva la seleccion;
`config`, `fonts` y `session` administran preferencias y persistencia.

## Limites conocidos

Windows esta probado localmente; Linux/macOS todavia requieren CI y prueba visual.
Claude Code y Codex mostraron sus pantallas iniciales de confianza de carpeta;
queda probar conversaciones largas, streaming e interrupcion con tareas reales.
La compatibilidad durante conversaciones prolongadas requiere validacion adicional.

El soporte de emoji compuestos y de color depende de las fuentes instaladas;
COLR v1/SVG/bitmap usan los fallbacks disponibles. IME, algunas combinaciones
de teclado y fuentes necesitan pruebas en cada sistema. No se
implementan todos los protocolos de xterm/Kitty ni persistencia de procesos vivos.

## Publicar el codigo

Ver [PUBLICATION.md](PUBLICATION.md) para revisar los archivos versionados
y evitar compartir perfiles, credenciales y artefactos de prueba locales.
