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

| Equipo | Uso | Por confirmar |
|---|---|---|
| Programador **K150** (`docs/programador-k150.md`) | Grabar las dos versiones | Versión de MicroBrn |
| Adaptador **USB-serie** (CP210x u otro) | T04, T06, T08 | Modelo y tensión de E/S (3,3 V o 5 V) |
| Osciloscopio **DSO3D12** | Períodos, frecuencias, ciclo de trabajo, niveles (T01, T02, T07, T08) | Ancho de banda, velocidad de muestreo, canales y precisión de la base de tiempos (anótalos aquí; de la base de tiempos depende que el criterio de ±1 % se pueda verificar) |
| Montaje de LED y pulsadores | T01–T03 | Resistencias y alimentación |

Anota en cada resultado el equipo, los ajustes del osciloscopio (base de tiempos, voltios por división, acoplamiento, nivel de disparo) y la versión del software que usaste.
Con el osciloscopio no hace falta cronómetro: en T01 el período de 1 s se mide con cursores en una base de tiempos lenta (del orden de 100–200 ms/div), y en T07 la frecuencia del PWM con la medición automática.

## Pruebas (cada una con su referencia y su versión PyxPic)

La columna de PIC dice dónde la prueba tiene sentido según los periféricos del chip; **n/a** es «el chip no tiene el periférico».

| Id | Prueba | Mide | 16F887 | 16F876A | 16F628A | 12F675/625 | Relacionado |
|---|---|---|---|---|---|---|---|
| T01 | Parpadeo de un LED (500 ms + 500 ms) | Período y ciclo de trabajo con osciloscopio | ✔ | ✔ | ✔ | ✔ | #16 |
| T02 | Pulsador → LED | Respuesta y rebotes | ✔ | ✔ | ✔ | ✔ | |
| T03 | Puerto completo: copiar PORTB a PORTD, con máscara | Niveles de los 8 pines | ✔ | ✔ (PORTB→PORTC) | ✔ (PORTB→PORTA) | n/a (un solo puerto de 6 bits) | #53 |
| T04 | UART: texto y eco a 9600 8N1 | Bytes recibidos en el PC | ✔ | ✔ | ✔ | n/a | #72 |
| T05 | EEPROM: escribir, apagar, leer | Valor tras el reencendido | ✔ | ✔ | ✔ | ✔ | #16 |
| T06 | ADC → UART | Valor frente a la tensión aplicada | ✔ | ✔ | n/a | solo la referencia (sin UART) | |
| T07 | PWM con CCP | Frecuencia y ciclo de trabajo | ✔ | ✔ | ✔ | n/a | |
| T08 | Pulsos medidos entre dos PIC y reportados por UART | Tiempos | ✔ (medidor) | | ✔ (generador) | | #87–#90 |
| T09 | I²C: escáner y lectura de un dispositivo | Direcciones y datos | ✔ | ✔ | n/a | n/a | #84 |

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
| Período o frecuencia | Dentro de ±1 % entre referencia y PyxPic, **y** cada una dentro de ±1 % de lo esperado | Con el DSO3D12, no con cronómetro; la incertidumbre de su base de tiempos debe ser menor que el margen |
| Valor de EEPROM | Idéntico | Tras apagar y encender |
| Tamaño del programa | Se anota (palabras de cada `.hex`), no es criterio de aprobado | Referencia: #87–#89 |

Los ±1 % son una propuesta de partida: si el oscilador interno de un chip concreto no alcanza esa exactitud ni en la referencia, se documenta y el criterio pasa a «igual que la referencia».

## Registrar la evidencia

Un archivo por prueba, PIC y fecha: `hardware/Txx-nombre/resultados/<PIC>-<AAAA-MM-DD>.md`, copiando `hardware/plantilla-resultado.md`.
Es obligatorio incluir: el `.hex` grabado de cada versión, el instrumento y la medida, y el veredicto **«coincide»**, **«difiere»** o **«sin probar»**.
Al cerrar cada prueba se actualiza la tabla de «Qué está probado» de `docs/programador-k150.md` y el estado de `TASKS.md`; no se afirma nada que no tenga su archivo de resultados.

## Rama

El trabajo va en la rama `pruebas-hardware`. Los resultados se suben con sus archivos; los hallazgos (diferencias, errores del compilador) van a issues aparte.
