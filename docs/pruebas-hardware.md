# Pruebas en hardware real

**Estado: plan.** Hoy solo hay confirmación en hardware de blink, EEPROM y UART del PIC16F887 con un K150 (`docs/programador-k150.md`, #16).
Todo lo demás se probó en el simulador o en Proteus. Este documento define cómo se prueba en placa, con los cuatro PIC disponibles, y dónde se guarda la evidencia.

## Regla: primero la herramienta oficial, después PyxPic

Cada prueba se hace **dos veces, en este orden**:

1. **Referencia.** El comportamiento se escribe en las herramientas del fabricante (MPLAB XC8 en C, o PIC-AS en ensamblador), se compila, se graba y se **mide**. Esto fija qué es «correcto» en esa placa:
   cableado, fusibles, tensión, tiempos reales. Si la referencia no funciona, el problema es el montaje, no PyxPic.
2. **PyxPic.** El **mismo comportamiento** en PyxPic (Python, BASIC o C), compilado con `pyxpic build`, grabado con el mismo programador y medido con el mismo instrumento.
3. **Comparación.** Se comparan las dos medidas (criterios abajo). Una diferencia es un hallazgo: se abre un issue con las dos medidas y los dos `.hex`.

Sin referencia que funcione no se prueba PyxPic. Sin medida no hay resultado: «parece que funciona» no es evidencia.

## Los cuatro PIC

| PIC | Device Pack | Notas |
|---|---|---|
| PIC16F887 | sí | El único probado en placa hasta hoy |
| PIC16F876A | sí | Sin ANSEL (los pines analógicos se pasan a digital con ADCON1) |
| PIC16F628A | sí | Sin ADC; comparadores; ver #87–#90 |
| PIC12F675 / PIC12F625 | **no** | El modelo exacto está por confirmar. Hoy no hay pack (#25 pide el PIC12F625): para este PIC se puede escribir y medir la **referencia**, pero no la parte PyxPic hasta que exista el pack |

## Equipo

![Equipo y conexiones](../hardware/diagramas/01-equipo.svg)

| Equipo | Uso | Notas |
|---|---|---|
| Programador **K150** (`docs/programador-k150.md`) | Grabar las dos versiones | Por anotar: versión de MicroBrn |
| Adaptador **USB-serie** (CP210x u otro) | T04, T05, T06, T08 | Por anotar: modelo y tensión de E/S (3,3 V o 5 V) |
| Osciloscopio **ZEEWEII DSO3D12** | Períodos, frecuencias, ciclo de trabajo, niveles (T01, T02, T07, T08) y, con su multímetro, tensiones (T06) | Especificaciones abajo |
| Montaje de LED, pulsadores y potenciómetro | T01–T03, T06 | Resistencias y alimentación en los esquemas |

### Osciloscopio DSO3D12 (datos del manual del fabricante)

| Característica | Valor del manual | Qué implica para las pruebas |
|---|---|---|
| Canales | 2 (CH1 no se puede apagar; CH2 sí) | T02: CH1 en el LED y CH2 en el pulsador (rebotes). Con CH2 encendido el ancho de banda baja a 60 MHz y baja el muestreo: irrelevante para señales de 1 Hz a kHz |
| Ancho de banda, muestreo, memoria | 120 MHz · 250 MSa/s · 128 K | Sobra para estas pruebas (la señal más rápida es el PWM, del orden de kHz) |
| Base de tiempos | 5 ns a 10 s por división, 12 divisiones | T01: 200 ms/div muestra 2,4 s, más de un período de 1 s |
| Exactitud de frecuencia | **±0,01 %** | Hace verificable el criterio de ±1 %. **No** alcanza para el criterio de 4 ppm de #90: ahí hace falta el medidor con el PIC16F887 o un analizador lógico |
| Mediciones automáticas | 14: frecuencia, período, ciclo de trabajo (+ y −), anchos de pulso +/−, Vmáx, Vmín, RMS… | T01 y T07: período, frecuencia y ciclo de trabajo directos, sin cursores |
| Cursores | Horizontales y verticales (Shift + s / Shift + ns) | Para medir a mano un período largo |
| Disparo | Flanco de subida o bajada; modo Auto, Normal y Single; nivel Auto o Manual; fuente CH1 o CH2 | Nivel manual a la mitad de VDD (≈1,65 V con 3,3 V) para un LED o un pin lento |
| Modo Roll | Se activa con la base de tiempos ≥ 200 ms | Con T01 a 200 ms/div la pantalla pasa a Roll; si estorba, apagar Roll o usar Stop/Single |
| Sondas | ×1 limita a unos 5 MHz y tiene mucha capacidad (>100 pF); ×10 es la normal | **Usar ×10** y ajustar `Menú → Canal → Sonda → 10X` para que coincida con el interruptor de la sonda. **No sondear OSC1/OSC2 del PIC16F876A con ×1**: su capacidad desafina el cristal |
| Multímetro | Tensión continua 600 mV a 600 V, ±(0,5 % + 3) | T06: tensión del cursor del potenciómetro frente al valor enviado por UART. No usarlo mientras se carga |
| Generador | 2,5 V de amplitud, onda cuadrada hasta 1 MHz | Útil para calibrar la sonda (cuadrada de 1 kHz, 2–3 V) antes de medir |
| Alimentación | Batería; no usar mientras carga si se mide un circuito no aislado | **No cargarlo por USB durante una medición** |

Al registrar un resultado, anota los ajustes del osciloscopio: base de tiempos, V/div, acoplamiento (DC), atenuación de la sonda (10X), nivel y flanco de disparo.

## Diagramas

El procedimiento y el pinout de cada PIC:

![Procedimiento de cada prueba](../hardware/diagramas/00-procedimiento.svg)

| PIC | Pinout con el uso de cada pin |
|---|---|
| PIC16F887 | [02-pinout-pic16f887.svg](../hardware/diagramas/02-pinout-pic16f887.svg) |
| PIC16F876A | [02-pinout-pic16f876a.svg](../hardware/diagramas/02-pinout-pic16f876a.svg) |
| PIC16F628A | [02-pinout-pic16f628a.svg](../hardware/diagramas/02-pinout-pic16f628a.svg) |
| PIC12F675 | [02-pinout-pic12f675.svg](../hardware/diagramas/02-pinout-pic12f675.svg) (pines de DS41190G p.4; sin Device Pack) |

Los diagramas de montaje de cada prueba y PIC están en `hardware/diagramas/` (`Txx-nombre-<pic>.svg`; la tabla de abajo los enlaza). Son diagramas **pictóricos**, al estilo de los de PicBrnCraft: el chip visto desde arriba con su número y función en cada pata, cables de colores por función (rojo VDD, oscuro GND, naranja MCLR, verde salida, azul TX, violeta RX), piezas reconocibles (resistencia con su código de colores, LED con su polaridad, pulsador, potenciómetro, cristal, PCF8574, adaptador USB-serie y la sonda del DSO3D12), una tabla «pata → qué es → a dónde va» y los pasos para armarlo.
Los números y nombres de pin salen de los datos de la skill `diagramas-pictoricos` (Device Packs de PyxPic `devices/*/pins.json` y DS41190G p.4 para el PIC12F675). En los PIC en DIP los pines de un puerto quedan repartidos a los **dos lados** del chip, y el dibujo lo respeta (un haz de cables por lado).
Se regeneran con la skill [`diagramas-pictoricos`](https://github.com/yetto-tools/skill-diagramas): `DIAGRAMAS_SKILL=RUTA/skills/diagramas-pictoricos/scripts python hardware/diagramas/generar_pictorico.py` (`generar.py` solo genera las figuras de contexto `00-procedimiento.svg` y `01-equipo.svg`).

**Son propuestas de montaje, todavía sin armar ni medir.** Valores típicos (330 Ω para un LED, 10 kΩ en MCLR y pulsadores, 4,7 kΩ en I²C, 22 pF con el cristal): compruébalos con tu alimentación y anota los que uses en el resultado.
En los tres PIC con oscilador interno se usa INTOSC a 4 MHz; el PIC16F876A **no tiene oscilador interno** y lleva cristal de 4 MHz con dos condensadores de 22 pF (es lo que usa `examples/python/PIC16F876A/blink_serial.py`).

## Pruebas (cada una con su referencia y su versión PyxPic)

La columna de PIC dice dónde la prueba tiene sentido según los periféricos del chip; **n/a** es «el chip no tiene el periférico». Cada celda enlaza el esquema.

| Id | Prueba | Mide | 16F887 | 16F876A | 16F628A | 12F675/625 | Relacionado |
|---|---|---|---|---|---|---|---|
| T01 | Parpadeo de un LED (500 ms + 500 ms) | Período y ciclo de trabajo | [✔](../hardware/diagramas/T01-parpadeo-887.svg) | [✔](../hardware/diagramas/T01-parpadeo-876a.svg) | [✔](../hardware/diagramas/T01-parpadeo-628a.svg) | [✔](../hardware/diagramas/T01-parpadeo-675.svg) | #16 |
| T02 | Pulsador → LED | Respuesta y rebotes (CH1 LED, CH2 pulsador) | [✔](../hardware/diagramas/T02-pulsador-887.svg) | [✔](../hardware/diagramas/T02-pulsador-876a.svg) | [✔](../hardware/diagramas/T02-pulsador-628a.svg) | [✔](../hardware/diagramas/T02-pulsador-675.svg) | |
| T03 | Puerto completo: copiar un puerto a otro, con máscara | Niveles de los 8 pines | [✔](../hardware/diagramas/T03-puerto-887.svg) (PORTB→PORTD) | [✔](../hardware/diagramas/T03-puerto-876a.svg) (PORTB→PORTC) | [solo salida](../hardware/diagramas/T03-puerto-628a.svg) (patrón en PORTB) | n/a | #53 |
| T04 | UART: texto y eco a 9600 8N1 | Bytes recibidos en el PC | [✔](../hardware/diagramas/T04-uart-887.svg) | [✔](../hardware/diagramas/T04-uart-876a.svg) | [✔](../hardware/diagramas/T04-uart-628a.svg) | n/a | #72 |
| T05 | EEPROM: escribir, apagar, leer | Valor tras el reencendido | [✔](../hardware/diagramas/T05-eeprom-887.svg) | [✔](../hardware/diagramas/T05-eeprom-876a.svg) | [✔](../hardware/diagramas/T05-eeprom-628a.svg) | [✔](../hardware/diagramas/T05-eeprom-675.svg) (destellos del LED) | #16 |
| T06 | ADC → UART | Valor enviado frente a la tensión (multímetro del DSO3D12) | [✔](../hardware/diagramas/T06-adc-887.svg) | [✔](../hardware/diagramas/T06-adc-876a.svg) | n/a (sin ADC) | n/a (sin UART) | |
| T07 | PWM con CCP | Frecuencia y ciclo de trabajo | [✔](../hardware/diagramas/T07-pwm-887.svg) | [✔](../hardware/diagramas/T07-pwm-876a.svg) | [✔](../hardware/diagramas/T07-pwm-628a.svg) | n/a | |
| T08 | Pulsos medidos entre dos PIC y reportados por UART | Tiempos | [medidor](../hardware/diagramas/T08-medidor-pulsos.svg) | | generador | | #87–#90 |
| T09 | I²C: escáner y lectura de un PCF8574 | Direcciones y datos | [✔](../hardware/diagramas/T09-i2c-887.svg) | [✔](../hardware/diagramas/T09-i2c-876a.svg) | n/a | n/a | #84 |

Cada prueba vive en `hardware/Txx-nombre/` con `referencia/` (código de XC8 o PIC-AS), `pyxpic/` (el mismo comportamiento) y `resultados/`.
El ejemplo hecho es **T01** (referencia en C para XC8 y versión PyxPic; ambas compilan, **aún sin grabar ni medir**).

## Compilar la referencia

```
# XC8 (C). El DFP del PIC se indica con -mdfp (la carpeta xc8 del DFP, p. ej. PIC16Fxxx 1.9.176)
xc8-cc -mcpu=16F887 -mdfp=<carpeta-xc8-del-DFP> -O1 blink.c -o blink_ref.hex
# PIC-AS (ensamblador)
pic-as -mcpu=16F887 -mdfp=<carpeta-xc8-del-DFP> blink.s -o blink_ref.hex
```

Los archivos intermedios (`.o`, `.p1`, `.elf`, `.s` generados…) no se versionan: solo el fuente y, en `resultados/`, los `.hex` que se grabaron.

## Qué se compara

| Medida | Criterio | Nota |
|---|---|---|
| Bytes por UART | **Idénticos** (mismos bytes, mismo orden) | Con la misma velocidad y el mismo reloj |
| Niveles de pines | Idénticos | Con el mismo cableado |
| Período o frecuencia | Dentro de ±1 % entre referencia y PyxPic, **y** cada una dentro de ±1 % de lo esperado | Con el DSO3D12 (±0,01 % de exactitud de frecuencia, según su manual), no con cronómetro. Para precisiones de ppm (#90) el osciloscopio no basta |
| Valor de EEPROM | Idéntico | Tras apagar y encender |
| Tamaño del programa | Se anota (palabras de cada `.hex`), no es criterio de aprobado | Referencia: #87–#89 |

Los ±1 % son una propuesta de partida: si el oscilador interno de un chip concreto no alcanza esa exactitud ni en la referencia, se documenta y el criterio pasa a «igual que la referencia». Las hojas de datos de esta gama dan el oscilador interno de 4 MHz calibrado de fábrica con ±1 % de exactitud (p. ej. DS41190G para el PIC12F675), así que no se espera mejor que eso en T01, T07 y T08.

## Registrar la evidencia

Un archivo por prueba, PIC y fecha: `hardware/Txx-nombre/resultados/<PIC>-<AAAA-MM-DD>.md`, copiando `hardware/plantilla-resultado.md`.
Es obligatorio incluir: el `.hex` grabado de cada versión, el instrumento y la medida, y el veredicto **«coincide»**, **«difiere»** o **«sin probar»**.
Al cerrar cada prueba se actualiza la tabla de «Qué está probado» de `docs/programador-k150.md` y el estado de `TASKS.md`; no se afirma nada que no tenga su archivo de resultados.

## Rama

El trabajo va en la rama `pruebas-hardware`. Los resultados se suben con sus archivos; los hallazgos (diferencias, errores del compilador) van a issues aparte.
