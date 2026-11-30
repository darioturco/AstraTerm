# Desarrollo de AstraTerm

AstraTerm es una terminal grafica con PTYs independientes, ventanas y pestanas,
renderizado Unicode, busqueda, seleccion, configuracion y restauracion de layouts.

## Areas pendientes

- Validar Linux y macOS con un escritorio real.
- Validar el traslado de pestanas entre monitores con distintas escalas.
- Ampliar compatibilidad con IME y distribuciones de teclado fisicas.
- Evaluar conversaciones largas, streaming, interrupciones y redibujado en TUIs.
- Medir CPU, memoria y respuesta con salida sostenida y muchas pestanas.
- Ampliar soporte de fuentes emoji COLR v1, SVG y bitmap.
- Evaluar integracion de shell para seguir cambios de directorio y comando.

## Arquitectura

`portable-pty` administra pseudoterminales; el fork de `vt100` interpreta
secuencias y grafemas; `eframe/egui` dibuja mediante OpenGL. Las colas y caches
estan acotadas. Las sesiones guardan metadatos y distribucion de ventanas,
sin persistir procesos ni salida de terminal.

Ver [VALIDATION.md](VALIDATION.md) para cobertura y limites de las pruebas.
