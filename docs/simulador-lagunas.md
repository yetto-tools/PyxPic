# Lagunas del simulador: qué falta, cómo se cierra y con qué prueba

Una **laguna** es algo que el simulador no sabe hoy con fundamento. Se cierra de una de tres maneras: **datasheet** (el dato existe y se implementa), **documento** (hace falta un PDF que todavía no está en el repo) o **banco** (el dato no existe en
ningún documento y se mide en el chip). Mientras una laguna está abierta, el simulador **no inventa**: usa el valor que da el datasheet o 0, y lo dice en `System::warnings`.

| Id | Laguna | Se cierra por | Estado | Prueba |
|---|---|---|---|---|
| L1 | Arranque en frío del LFINTOSC (31 kHz) tras SLEEP con el LFINTOSC apagado | **banco** | **Abierta.** El modelo ya está (`osc.lfintosc_start_us`, retardo medido desde el evento); falta el valor | [C20](../hardware/calibracion/C20-lfintosc-arranque/README.md) + `calibracion.rs` |
| L2 | Arranque del oscilador al despertar de SLEEP (HFINTOSC OS10, OST de 1024 TOSC) y al encender (PWRT, OST) | datasheet | **Cerrada.** `Oscillator::wake_delay`, `System::power_on_delay_ps` | `crates/pyxpic-sim/tests/startup.rs` |
| L2b | El arranque del HFINTOSC solo usa el valor de 5 V (3 / 6 / 11 µs); la tabla OS10 también da 3 V y 2 V | datasheet | Abierta, trivial: transcribir las otras dos filas y elegir por VDD | por escribir junto con el dato |
| L3 | OSCTUNE: cuánto mueve la frecuencia cada paso de TUN (el datasheet solo da máximo, mínimo y "calibrado") | **banco** | **Abierta.** Escribir OSCTUNE avisa y no cambia nada | [C21](../hardware/calibracion/C21-osctune/README.md) |
| L4 | Canales internos del ADC (CVREF, referencia fija de 0,6 V) | datasheet | **Cerrada**: CVREF por la ecuación 8-1 y la referencia fija (tabla 17-9, 0,5/0,6/0,7 V) las pone el módulo de comparadores y el ADC las lee en los canales 14 y 15 (`comparator.rs`, pruebas en `pyxpic-sim/tests/comparator.rs`) | — |
| L5 | ADC con SLEEP: con reloj ≠ FRC aborta y apaga el módulo; con FRC y ADIE = 0 se apaga al terminar; tras abortar con GO hay 2 TAD de espera | datasheet (9.2.3 y 9.2.4, p.102) | **Cerrada.** `adc.rs` | `crates/pyxpic-sim/tests/adc.rs` |
| L5b | En qué estado queda `GO/DONE` tras abortar por SLEEP, y si el módulo reanuda solo | **banco** | **Abierta.** El simulador lo deja en 1 y avisa; `calibracion.rs` **falla** si el chip muestra otra cosa | [C22](../hardware/calibracion/C22-adc-sleep/README.md) |
| L6 | `RSS` del interruptor de muestreo a VDD distinto de 5 V (sale de una gráfica) | datasheet (leer mejor la figura) o banco | Aceptada como aproximación: a 2 V el simulador usa 11 kΩ; el efecto sobre la adquisición es de décimas de µs | — |
| L7 | Errata por revisión de silicio (`errata.json`) | **documento** | **Abierta.** Esquema, cargador y pruebas listos; ningún chip tiene errata | Poner en `docs/datasheets/` el PDF original de errata de cada chip (p. ej. DS80151 para PIC16F627A/628A/648A; el de la familia PIC16F882/883/884/886/887) y transcribirlo con página |
| L8 | Curvas VOH/VOL contra corriente (el datasheet da dos puntos; la curva es una gráfica) | **banco** | **Abierta.** Hace falta para el modelo de pines (M3) | [C23](../hardware/calibracion/C23-pines-voh-vol/README.md) |
| L9 | Dispersión entre chips de TWDT y de la frecuencia del HFINTOSC (hoy se usa el típico; `ErrorProfile::Sampled` solo existe para el ADC) | **banco** | **Abierta.** Para el perfil de chip individual (M3) | [C24](../hardware/calibracion/C24-wdt-oscilador/README.md) |
| L10 | Tolerancias dependientes de VDD y temperatura (oscilador, WDT, umbrales) | datasheet + M3 | Abierta: el datasheet da bandas, no curvas; entran con la semilla por chip | M3 |
| L11 | Ruido de una entrada flotante y ruido de lectura del ADC | **banco** | Abierta, sin prueba preparada: no existe en el datasheet; llega con el modelo de pines | por diseñar con M3 |
| L12 | Fuentes INT y de cambio en PORTB (necesitan pines) | modelo de pines | Abierta: hasta M3 las pruebas levantan la bandera desde fuera | M3 |
| L13 | EEPROM: qué queda en el byte si un reinicio o un corte de alimentación interrumpe la escritura (el datasheet solo dice que sube `WRERR`) | **banco** | **Abierta.** El simulador conserva el valor anterior y avisa. Prueba por diseñar (C25: cortar VDD a mitad de escritura y leer el byte) | por diseñar |
| L14 | EEPROM: qué pasa al pasar de la endurancia garantizada (100 K, D120): hoy solo se avisa; no se simula el fallo del byte | **banco / documento** | Abierta, sin prueba (medir exigiría cientos de miles de escrituras) | — |
| L15 | EEPROM del PIC16F628A: la tabla de DS40044G (p.141) no se pudo leer con certeza, así que `electrical.json` no trae su tiempo de escritura y el simulador no la modela (avisa) | **documento** | Abierta: leer la tabla 17-1 de DS40044G como imagen y transcribirla | — |
| L16 | EUSART TX: cuándo empieza el bit de inicio respecto a la escritura de `TXREG`. El texto de DS40001291H dice «inmediatamente» (en un TCY) pero la figura 12-3 lo alinea con la salida del BRG; el simulador lo empieza al terminar el ciclo de la escritura (como el simulador de MPLAB) | **banco** | **Abierta.** Prueba por diseñar (C25): marcador en un pin al escribir `TXREG` y flanco del bit de inicio en el DSO3D12, con fases distintas del BRG | por diseñar |
| L17 | EUSART RX: la fase del reloj de 16× (el BRG corre libre; el simulador la toma de la última escritura de `SPBRG`, p.160). Mueve el centro de muestreo hasta 1/16 de bit | **banco** | Abierta; efecto acotado (±1/16 de bit) y ya incluido en la tolerancia de velocidad | C25 |
| L18 | EUSART: modo síncrono, `SENDB` (carácter de ruptura), `ABDEN` (autobaudios), `WUE` y recepción durmiendo no se modelan (avisan al usarlos) | datasheet | Abierta: está descrito en el capítulo 12; falta implementar | por escribir |
| L19 | ECCP1: puente completo, medio puente, banda muerta, apagado automático y dirección de salidas (`P1M ≠ 00`, `PWM1CON`, `ECCPAS`, `PSTRCON`) no se modelan (avisan); solo sale P1A | datasheet | Abierta: está descrito en el capítulo 11; falta implementar | por escribir |
| L20 | PWM: qué hace el pin en el primer periodo tras activar el módulo (el simulador sigue el texto: el pin sube en el primer `TMR2 = PR2`, no antes) y al cambiar `CCPxCON`/`TRIS` con el PWM corriendo | **banco** | **Abierta.** Se mide con la prueba T07 de `hardware/` más un caso con marcador al activar `CCPxCON` | T07 / por diseñar |
| L21 | Captura: el flanco se ve al terminar el ciclo en que ocurre (el hardware sincroniza la entrada con el reloj y exige un ancho mínimo, tabla de requisitos del pin CCP) y leer `PORTC` no devuelve el nivel del pin del PWM | datasheet | Abierta: transcribir el requisito de ancho de pulso y modelar la lectura del pin | por escribir |

## Cómo se cierra una laguna de banco

1. Se arma la prueba `Cxx` (montaje, firmware de XC8 que **compila** con el DFP local, plantilla de resultados).
2. Se mide, se guarda `resultados/<PIC>-<fecha>.json` con el `.hex` grabado y los ajustes del instrumento.
3. `cargo test -p pyxpic-sim-conformance --test calibracion` valida la medida contra el datasheet y contra lo que el simulador supone. Si la medida **contradice** al simulador (L5b) la prueba falla diciendo qué archivo corregir.
4. `python hardware/calibracion/aplicar.py <archivo>.json --write devices/<chip>/electrical.json` añade el parámetro con su cita a la medida.
5. Se actualiza esta tabla: la laguna pasa a **Cerrada** con el número de capturas, chips y condiciones.

## Una corrección a los procedimientos que circulaban

El planteamiento original de la prueba del LFINTOSC despertaba con `RB0/INT` y un generador de 2,5 V con el PIC a 3,3 V diciendo que esa entrada es TTL. **No lo es**: la función `INT` de RB0 es Schmitt Trigger (DS40001291H tabla 1-2, p.19) y
exige 0,8·VDD = 2,64 V (D041, p.245), por encima de los 2,5 V del generador. Con ese montaje el PIC nunca despertaría y se mediría solo un tiempo de espera. C20 usa la interrupción por cambio de `RB4` (entrada TTL, 1,63 V a 3,3 V).
Además `INTOSCIO`/`INTOSC` no son nombres de `FOSC` de este chip en XC8 (son `INTRC_NOCLKOUT`/`INTRC_CLKOUT`, `devices/pic16f887/config.json`), y tras `SLEEP` el marcador del código sube 1,75 ciclos de 129 µs después del primer reloj, de modo que
hay que restarlos (C20 lo hace con la corrida B, que mide el periodo real de CLKOUT).

| L22 | Comparadores: tiempo de respuesta (CM04) y offset (CM01) dentro de su rango; asentamiento de la polarización al encender (~1 µs, nota de la fig. 8-5); qué ve CxIF exactamente si se lee CMxCON0 justo en el ciclo del cambio | silicio | Abierta: el datasheet da solo típico/máximo; falta medir con generador y DSO | por escribir |
| L23 | Comparadores: salida de CVREF al pin RA2 (VROE), C2SYNC y T1GSS (C2OUT como compuerta de Timer1) | datasheet | Abierta: se avisa y no se modela | — |
| L24 | SPI maestro: retardo de la escritura de `SSPBUF` al primer flanco de SCK/SDO (el modelo lo toma como 0); fase de TMR2/2 respecto a la escritura (el modelo usa 2 periodos de Timer2 por bit desde la escritura) | silicio | Abierta: medir con DSO la escritura (pin de marca) contra el primer flanco, en los tres FOSC/n y TMR2/2 | por escribir |
| L25 | MSSP: qué hace un maestro SPI si `BF = 1` al terminar un byte (el modelo sobrescribe `SSPBUF`); si el esclavo levanta `SSPIF` con `SSPOV` (el modelo sí); tiempo de retención de SDI al muestrear con `SMP = 1` (1 ps antes del flanco) | silicio | Abierta: el datasheet no lo dice | por escribir |
| L26 | I2C no modelado: direccionamiento de 10 bits, maestro controlado por firmware (`SSPM = 1011`), máscara `SSPMSK`, varios maestros más allá de la pérdida de arbitraje al enviar y la colisión al empezar el Start (BCLIF en Stop/ACK/recepción/Start repetido), SS como control del maestro SPI | datasheet | Abierta: el modo avisa y solo detecta Start y Stop | — |
| L27 | I2C: tiempos finos que el datasheet da solo como parámetros: retención y preparación de SDA respecto a SCL (106/107), muestreo del bus una vez por ciclo de máquina (el modelo ve los flancos al instante), punto exacto de muestreo de SDA en la recepción del maestro (el modelo: al final del tiempo alto) y del ACK | silicio | Abierta: medir con DSO (maestro a 100/400 kHz y 1 MHz) | por escribir |
| L28 | I2C esclavo: si estira SCL con `BF`/`SSPOV` en 1; si sube `SSPIF` con `SSPOV` (el modelo no); qué saca si se sube `CKP` sin escribir `SSPBUF` (el modelo: el último valor escrito); `BF` en transmisión (el modelo la sube al escribir y la baja tras el octavo pulso) | silicio | Abierta: el datasheet no lo dice | por escribir |
