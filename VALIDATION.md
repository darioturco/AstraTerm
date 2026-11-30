# Validacion

## Comandos

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked
```

La suite predeterminada tiene 58 tests y dos pruebas optativas ignoradas.
Estas ultimas leen historiales locales o inician una CLI instalada y deben
solicitarse explicitamente. No son necesarias para compilar el proyecto.

## Cobertura automatizada

- PTY real: entrada, dimensiones iniciales, resize y aislamiento de terminales.
- Traslado de pestanas: continuidad de proceso y rechazo de destinos invalidos.
- Teclado, seleccion, copia, busqueda, scrollback y secuencias VT/OSC.
- Unicode: grafemas, anchos, acentos, variaciones y contenido copiado.
- Configuracion y sesiones: escritura atomica, bloqueos y validacion de layouts.
- Historial con fixtures sinteticas: lectura, filtros, errores y reanudacion.
- Canal de instancia: argumentos literales y autenticacion de aperturas.
- Cierre y terminacion de procesos descendientes.

## Pruebas de escritorio

Las herramientas de `tools/` permiten comprobar la interfaz en Windows con
perfiles de prueba independientes. Requieren un escritorio interactivo;
las capturas y resultados se generan bajo `target/` y no se distribuyen.

- `windows_smoke.py`: teclado, pestanas, resize, cierre y restauracion.
- `history_smoke.py`: busqueda, foco y reanudacion con datos sinteticos.
- `multiwindow_smoke.py`: separar y juntar pestanas, cancelar arrastre,
  continuidad de la shell y cierre de la ventana principal.
- `examples/compatibility.rs`: fixture visual de colores y Unicode.

## Limites

La interfaz y el arrastre estan comprobados en Windows. Linux, macOS,
monitores con escalas diferentes, IME fisico y tareas prolongadas de agentes
requieren validacion adicional. Las pruebas sinteticas no garantizan
compatibilidad con todas las TUIs, fuentes ni distribuciones de teclado.
