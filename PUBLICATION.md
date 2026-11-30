# Publicar el repositorio

El codigo se comparte directamente con Git. Antes de cada push, revisar los
archivos versionados y el diff:

```sh
git status --short
git ls-files
git diff --cached
```

No agregar perfiles, credenciales, conversaciones, capturas ni registros de
terminal. Los archivos ignorados no se envian mediante un push normal; un
archivo ya versionado requiere una revision independiente de su historial.

Comprobar la compilacion con las dependencias indicadas en README:

```sh
cargo test --locked
cargo build --release --locked
```

Los binarios ConPTY y el fork de vt100 conservan sus licencias de terceros.
El origen y el hash del paquete ConPTY estan en `assets/conpty/README.txt`.
