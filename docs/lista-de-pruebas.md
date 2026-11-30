# Lista de pruebas para confirmar que funciona

Marca cada caja con lo que **tú** veas. Los comandos van desde la raíz del repositorio (`PyxPic/`) con `cargo build -p pyxpic-cli` hecho (usa `target/debug/pyxpic`).
Lo que no se pueda comprobar sin equipo (MPASM, programador, osciloscopio) está al final y se marca como pendiente, no como probado.

## 1. Automáticas (sin hardware)

- [ ] `cargo test --workspace` termina sin fallos (tarda ~2 min por la prueba larga del simulador).
- [ ] `cargo fmt --check` y `cargo clippy --workspace` sin avisos.
- [ ] Con XC8 instalado: `PYXPIC_TEST_PIC_AS=<pic-as.exe> PYXPIC_TEST_XC8_DFP=<dfp>/xc8 cargo test -p pyxpic-cli --test cli emit_asm` pasa (2 pruebas, una compara con PIC-AS real).

## 2. #55: `build --emit asm`

1. [ ] `pyxpic build examples/python/gpio/blink.py --emit asm -o /tmp/b.hex` crea `b.hex` **y** `b.s`.
2. [ ] `b.s` se lee bien: tiene `PROCESSOR 16F887`, `CONFIG …` con nombres, etiquetas `main:`/`configurar:`, y comentarios `; blink.py:17  RD0.toggle()`.
3. [ ] `pyxpic asm b.s -o /tmp/b2.hex` y `diff` de las líneas de datos de `b.hex` y `b2.hex`: iguales.
4. [ ] (con XC8) `pic-as -mcpu=16F887 -mdfp=<dfp>/xc8 -xassembler-with-cpp b.s -o b3.hex` ensambla y da el mismo contenido.
5. [ ] Repetir con otro ejemplo con interrupciones o ADC (`examples/python/adc/*`) y con el 16F876A (`examples/python/PIC16F876A/*`).
6. [ ] Que falle bien: `pyxpic build x.c --emit asm` o `--emit foo` dan un mensaje de uso, no un pánico.

## 3. #56: `asm --from-mpasm`

1. [ ] `pyxpic asm --from-mpasm examples/asm/mpasm/blink_rd0.asm -o /tmp/m.s` → «0 avisos, 0 lineas sin convertir».
2. [ ] `pyxpic asm /tmp/m.s -o /tmp/m.hex` ensambla sin errores.
3. [ ] Un número sin prefijo se trata como hex: `movlw 10` sale `movlw 0x10`; `movlw .10` sale `10`.
4. [ ] `__CONFIG _CONFIG1, …` sale como `CONFIG CONFIG1 = 0x….` con el comentario de ajustes.
5. [ ] Un programa con `udata`/`res` sale con `; MPASM sin convertir:` y el código de salida 1 (`echo $?`).
6. [ ] **Pendiente (necesita MPASM real):** ensamblar el `.asm` original con MPASM y comparar su `.hex` con el del `.s` convertido. Sin esto el criterio «mismo .hex que MPASM» no está verificado.

## 4. Ya entregado antes (comprobar de nuevo si cambió el entorno)

- [ ] #53 SDK GPIO: `docs/sdk-gpio.md`; `PORTD.write(0x0F)` y la configuración por máscara compilan y simulan.
- [ ] Extensión de VS Code 0.1.42 instalada: panel Pinout a la derecha, terminal serial en el panel inferior, canal de salida «PyxPic» con marcas de tiempo.
- [ ] `cd vscode-pyxpic && npm run test:vscode` pasa en un VS Code real.

## 5. Con hardware (rama `pruebas-hardware`, issue #96)

- [ ] T01 en el 16F887: referencia XC8/PIC-AS primero, luego PyxPic; medir con el DSO3D12. Ver `docs/pruebas-hardware.md`.
- [ ] No dar un resultado por bueno sin captura o medida guardada.
