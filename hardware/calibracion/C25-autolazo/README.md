# C25 · El PIC se mide a sí mismo (EUSART, SPI y pin flotante) · PIC16F887

**Lagunas L35, L25 y L31** (`docs/simulador-lagunas.md`). Lo que el datasheet no dice y el simulador supone; aquí lo responde el propio chip con **tres puentes y un USB-serie** (sin DSO ni generador).

| Laguna | Qué se pregunta | Qué supone el simulador |
|---|---|---|
| L35 | `SENDB`: ¿la ruptura que el chip recibe de sí mismo da `FERR` = 1, `RCREG` = 0, `RCIF` = 1, con `TX9` = 0 y 1? ¿`SENDB` se borra solo? | sí (`eusart.rs`) |
| L35 | `ABDEN` con un 0x55 de ~8 ms (BRGH = 0, BRG16 = 0: reloj FOSC/512 = 128 µs): ¿qué cuenta deja en `SPBRGH:SPBRG`? ¿hace falta `CREN`? ¿`RCREG` y `RCIF`? | `⌊ventana / reloj⌋` (sin sumar 1), sin exigir `CREN`, `RCIF` con un 0x00 |
| L35 | `WUE` con `CREN` = 1 y con `CREN` = 0: ¿`RCIF` con la línea aún baja? ¿`WUE` se borra con el flanco de subida? ¿`RCREG`? | `RCIF` solo con `CREN` = 1; `WUE` se borra al subir la línea; `RCREG` = 0 |
| L25 | Maestro SPI con `BF` = 1 al terminar el segundo byte (sin leer `SSPBUF` entre medias): ¿qué queda en `SSPBUF`, `BF`, `SSPOV`, `WCOL`, `SSPIF`? | sobrescribe `SSPBUF` (queda el segundo byte, 0x22 en lazo) |
| L31 | `PORTB ^= 4` sobre un pin de entrada **flotante**: ¿qué latch queda? (lee el pin, escribe el latch) | dato informativo: el motor nuevo lee 0 y avisa |

## Montaje

- PIC16F887 a 5,0 V (4 MHz interno), `MCLR` con pull-up.
- Un nudo con **RC7 (RX, pin 26)**, **RC6 (TX, pin 25)** y **RB1 (pin 34)** unidos. Nunca manejan a la vez: el firmware suelta lo que no usa (RB1 de entrada y `TXEN` = 0 mientras no toca).
- **RC5 (SDO, pin 24) con RC4 (SDI, pin 23)**: lazo del SPI.
- **RB2 (pin 35) al aire**, sin pull-up (`WPUB` = 0, `nRBPU` = 1): es el pin flotante de L31. Sin dedos ni cables cerca.
- **USB-serie** escucha en RC6 (9600 8N1), con GND común, terminal en hexadecimal.

## Procedimiento

1. Firmware `referencia/c25_autolazo.c` (`PYXPIC_DFP=<atpack> pyxpic build c25_autolazo.c -mcpu=16F887`); grabar con el K150 y anotar el marcado del chip y el `DEVID/REV`.
2. El chip repite en bucle (cada ~0,5 s) los informes `A5 5A id n d0..` descritos en el encabezado del `.c`. Lo que el chip se manda a sí mismo (rupturas, 0x55) también pasa por RC6: el receptor sincroniza con `A5 5A`.
3. Registra **al menos 5 vueltas completas**. Cada informe es un objeto `{ "id": …, "data": [bytes en decimal] }` en `reports` (ver `resultados/plantilla.json`).
4. Para cada autobaudios, la variante `v` (0..3) usa bits de `1024 + 32·v` µs más 2 µs de instrucciones; las dos primeras con `CREN` = 1 y las otras con `CREN` = 0. Eso reparte la fase del reloj de 128 µs respecto al primer flanco y deja ver el redondeo.

## Qué cierra y qué falla

`calibracion.rs` (`c25_*`) **falla con el cambio a hacer** si el chip contradice al simulador:

- `FERR`/`RCREG`/`RCIF`/`SENDB` de la ruptura → `eusart.rs` (`schedule_tx`, `brk_end`).
- La cuenta de autobaudios: el simulador espera una diferencia media de ≈ −0,5 relojes respecto a la ventana exacta (cuenta `⌊·⌋`); si sale ≈ +1 el contador «empieza en 1» y hay que sumar 1 en `run_abd`; si `ABDEN` no termina con `CREN` = 0, hay que exigirlo.
- `WUE` con `CREN` = 0: si el chip sube `RCIF`, hay que cambiar `present_rx` y `tick_asleep`.
- `SSPBUF` ≠ 0x22 con `BF` = 1 → corregir el maestro de `mssp.rs`.
- El informe 6 (L31) no se compara: es el dato que decide si el motor debe leer el pin o el latch en el RMW sobre un pin flotante.

No se mide aquí (necesitan DSO): L22, L24, L27, L30, L32 y L33; ni los esclavos I2C (L28), que piden un segundo dispositivo.
