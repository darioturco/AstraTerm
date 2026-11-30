<p align="center">
  <img src="assets/astraterm.png" alt="AstraTerm" width="112">
</p>

<h1 align="center">AstraTerm</h1>

<p align="center">
  Una terminal de escritorio en Rust para tus shells y agentes de código.
</p>

<p align="center">
  <a href="https://github.com/darioturco/AstraTerm/actions/workflows/ci.yml"><img src="https://github.com/darioturco/AstraTerm/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <img src="https://img.shields.io/badge/version-0.5.0-0891b2" alt="Versión 0.5.0">
  <img src="https://img.shields.io/badge/Rust-stable-dea584?logo=rust" alt="Rust estable">
</p>

<p align="center">
  <a href="#inicio-rápido">Inicio rápido</a> ·
  <a href="#atajos">Atajos</a> ·
  <a href="docs/USAGE.md">Guía de uso</a> ·
  <a href="PLAN.md">Desarrollo</a>
</p>

---

AstraTerm reúne shells, **Claude Code**, **Codex** y **OpenCode** en ventanas y
pestañas independientes. Podés organizar tu espacio con el mouse, buscar en la
salida y retomar conversaciones desde un panel de historial local.

## Qué ofrece

- **Pestañas que podés mover entre ventanas.** Arrastralas a otra barra para
  juntarlas o al escritorio para separarlas. Sus terminales siguen ejecutándose.
- **Un lanzador para shells y agentes.** Elegí el comando y la carpeta de trabajo;
  renombrá, reiniciá y organizá cada pestaña.
- **Historial de conversaciones.** Buscá sesiones locales de Claude Code, Codex y
  OpenCode y reabrilas en una pestaña. El panel empieza oculto.
- **Búsqueda y selección.** Buscá en la salida y el scrollback, copiá selecciones
  y abrí enlaces con Ctrl+clic.
- **Colores y Unicode.** ANSI, 256 colores, RGB, fuentes configurables, CJK y
  grafemas compuestos; el soporte de emoji depende de las fuentes instaladas.
- **Tu distribución, guardada.** Restaurá ventanas y pestañas sin ejecutar sus
  comandos automáticamente.

## Inicio rápido

Necesitás **Rust estable** y las herramientas de compilación de tu sistema.

```sh
git clone https://github.com/darioturco/AstraTerm.git
cd AstraTerm
cargo run --locked
```

Para generar el ejecutable optimizado:

```sh
cargo build --release --locked
```

Queda en `target/release/astra-term` o `target/release/astra-term.exe` en Windows.
En Windows, mantené junto al ejecutable `conpty.dll`, `OpenConsole.exe` y
`CONPTY-LICENSE.txt`, que la compilación copia a esa misma carpeta.

### Plataformas

| Sistema | Requisitos | Estado |
| --- | --- | --- |
| Windows | Windows 10 1809 o posterior, MSVC Build Tools y Windows SDK | Interfaz y arrastre probados |
| Linux | Escritorio X11/Wayland, bibliotecas de desarrollo y EGL/OpenGL | Validación visual pendiente |
| macOS | Herramientas de línea de comandos de Xcode | Validación visual pendiente |

En Debian/Ubuntu, instalá las dependencias gráficas antes de compilar:

```sh
sudo apt-get install libx11-dev libxcursor-dev libxi-dev libxrandr-dev libwayland-dev libxkbcommon-dev libegl1-mesa-dev
```

Cada plataforma requiere su propia compilación. La CI está configurada para
Windows, Linux y macOS.

### Elegir shell o carpeta

```sh
# Abrir en una carpeta
cargo run --locked -- --cwd /path/to/project

# Usar una shell explícita
cargo run --locked -- powershell.exe -NoLogo
```

En Windows se prefiere Git Bash cuando está instalado, con CMD como alternativa.
Los agentes se instalan por separado y deben estar disponibles en `PATH`.

## Organizar las ventanas

1. Creá pestañas con **+** y ventanas con **Ventana +**.
2. Arrastrá una pestaña a la barra de otra ventana. Una línea azul indica dónde
   se insertará.
3. Soltala fuera de las ventanas para separarla, o pulsá **Escape** para cancelar.

El traslado conserva el proceso, la salida, la selección y la búsqueda.
Funciona entre ventanas de un mismo perfil, con hasta 12 pestañas por ventana y
32 ventanas por perfil. El menú contextual también permite separar una pestaña.

## Atajos

| Acción | Atajo |
| --- | --- |
| Nueva pestaña | `Ctrl+Shift+T` |
| Abrir el lanzador | `Ctrl+Shift+P` |
| Cambiar de pestaña | `Ctrl+Tab` / `Ctrl+Shift+Tab` |
| Cerrar pestaña | `Ctrl+Shift+W` |
| Buscar en la terminal | `Ctrl+F` |
| Mostrar u ocultar historial | `Ctrl+Shift+H` |
| Buscar conversaciones | `Ctrl+Shift+F` |
| Copiar selección | `Ctrl+Shift+C` |
| Pegar | `Ctrl+Shift+V` |
| Mover pestaña | `Alt+Shift+←` / `Alt+Shift+→` |

En macOS también se admiten `Cmd+T`, `Cmd+W`, `Cmd+C` y `Cmd+V`.
`Ctrl+C` copia cuando hay una selección; de lo contrario, interrumpe el proceso.

## Configuración y datos locales

El engranaje abre la configuración de fuentes, colores, shell y límites.
[config.example.toml](config.example.toml) muestra las opciones del archivo.

| Sistema | Perfil predeterminado |
| --- | --- |
| Windows | `%APPDATA%/AstraTerm` |
| Linux | `$XDG_CONFIG_HOME/AstraTerm` o `~/.config/AstraTerm` |
| macOS | `~/Library/Application Support/AstraTerm` |

Usá `--config-dir /path/to/profile` para elegir un perfil independiente.

El historial consulta archivos locales de los agentes y abre las bases SQLite
en modo de solo lectura. No copia conversaciones al perfil de AstraTerm ni lee
archivos de autenticación. Reabrir una conversación inicia la CLI correspondiente.

La sesión guarda títulos, directorios, comandos y distribución de ventanas;
**no guarda la salida ni recupera procesos vivos**. Evitá pasar secretos como
argumentos: los flags de credenciales reconocidos se omiten al guardar, pero
otros argumentos pueden persistirse.

## Desarrollo

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked --examples
```

- [Guía de uso](docs/USAGE.md): controles, configuración, historial e integración con el Explorador.
- [Validación](VALIDATION.md): cobertura automatizada y pruebas de escritorio.
- [Desarrollo pendiente](PLAN.md): compatibilidad y áreas por ampliar.

El proyecto usa `eframe/egui`, `portable-pty` y un fork de `vt100` incluido en
`vendor/`. Las licencias de terceros se conservan junto a sus archivos.

## Límites actuales

Linux/macOS, monitores con distintas escalas, IME físico y conversaciones
prolongadas con agentes requieren validación adicional. El renderizado de emoji
depende de las fuentes; COLR v1, SVG y bitmap no tienen soporte específico.
AstraTerm está en desarrollo y no implementa todos los protocolos de xterm/Kitty.
