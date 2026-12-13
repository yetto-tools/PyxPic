# Punto de continuación (2026-12-03)

Nota de relevo para otra sesión, otro agente u otra PC. Bórrala cuando deje de hacer falta.

## Dónde está el trabajo

Rama **`test/xc8-battery`** (contiene todo). Se apila así:

```
develop (subida)  ->  fix/c-bit-rules (#98 + fmt/clippy)  ->  test/xc8-battery (#110, esta nota)
```

Ninguna de las dos ramas nuevas está integrada en `develop`.

## Hecho

- En `develop`: extensión de VS Code (DFP desde `.atpack`, elegir compilador, botones y atajos en la barra de estado) y arreglos de `PCLATH` hacia `main`, `printf` y `ceil`.
- #98 (parcial): `__bit` rechaza lo que XC8 rechaza (`PYC2026`).
- `cargo fmt` y `clippy` en verde con Rust 1.97.1 (la versión del CI).
- #110 (parcial): `crates/pyxpic-c/tests/compile.rs` compara programas enlazados contra XC8 v4.00: `string`/`stdlib`/`ctype`, `sprintf`, `float`/`math`, varios archivos, bancos altos y una función compartida con la interrupción. Todos dan los mismos bytes. 947 pruebas, 0 fallos.
- Issues: cerradas #8, #20, #26, #32, #87; creada #112; actualizadas las notas de otras.

## Diferencias con XC8 halladas

Corregidas (2026-12-06, sin integrar aún):

1. `memcpy(buf, "AB", 2)` y `memcmp(buf, "AB", 2)`: el compilador elige `__memcpy_r` / `__memcmp_mr` cuando el origen es un literal o una tabla `const`.
2. Un programa que solo usa `sprintf` ya enlaza: `lib/putch.c` pone un `putch` vacío que solo se enlaza si el programa no define el suyo.

Pendientes:

3. Un arreglo de RAM no se puede pasar a un parámetro `const uint8_t *` (`PYC2001`, «punteros a arreglos de RAM»). No es un arreglo acotado: un `const T *` es hoy un índice a la tabla de textos en ROM (`CType::Text`), y aceptar RAM exige punteros etiquetados con una bifurcación en cada lectura. Valorar una issue de diseño.
4. `extern const` no se admite (ya está en #105).

## Siguiente

1. #110, lo que falta: `__persistent` tras reinicio contra XC8, límites de tamaño y comparar palabras de programa y RAM contra XC8; `printf` con `putch` por UART.
2. Diferencia 3 (diseño de punteros) y 4 (#105).
3. #98: empaquetar 8 `__bit` por byte.
4. Integrar las ramas en `develop`.
5. Después: #97, #99, #101 (orden por prioridad acordado: red de pruebas, correcciones C/XC8 acotadas, C y ensamblador amplios, resto).

Sin probar en hardware (#111, #96). La barra de estado y el selector de compilador no se han visto dentro de VS Code (#109).

## Preparar otra PC

```
git fetch origin && git switch test/xc8-battery
rustup toolchain install 1.97.1 --component clippy,rustfmt
cargo +1.97.1 fmt --all --check
cargo +1.97.1 clippy --locked --workspace --all-targets -- -D warnings
cargo +1.97.1 test --locked --workspace
cargo +1.97.1 build --release --locked -p pyxpic-cli
```

Pruebas contra XC8 (sin estas variables se omiten): `PYXPIC_TEST_XC8_CC` = ruta de `xc8-cc`, `PYXPIC_TEST_XC8_DFP` = carpeta `xc8` del DFP PIC16Fxxx extraído, `PYXPIC_TEST_PIC_AS` = ruta de `pic-as`, `PYXPIC_TEST_XC8_DFP_PIC18` = carpeta `xc8` del DFP PIC18Fxxxx (`crates/pyxpic-pic18`).

Extensión: `cd vscode-pyxpic && npm test && npx @vscode/vsce package && code --install-extension pyxpic-ide-*.vsix --force`. Ajustes: `pyxpic.executable`, `pyxpic.devicesDir`, `pyxpic.dfpPath`, `pyxpic.picAsPath` (apunta a `pic-as`, no a `xc8-cc`). Con perfiles de VS Code, cada perfil tiene su `settings.json`.

Si `cargo test` falla buscando archivos en otra carpeta, `target/` viene de otra ruta: `cargo clean`.
