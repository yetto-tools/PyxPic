# SDK: acceso a pines (`pyxpic.periph.gpio`)

**Estado: primer corte implementado; puertos completos (#53) añadidos.** Todo se resuelve al compilar; el MCU ejecuta solo instrucciones nativas
(sin intérprete ni runtime Python). Los nombres siguen la idea de MicroPython (`on/off/toggle/value`) pero PyxPic **no** es MicroPython.

## Decisión de diseño: los pines son nombres predeclarados

```python
from pyxpic.device import PIC16F887
from pyxpic.periph.gpio import RD0, RB0

def main() -> None:
    RD0.output()
    RB0.input()
    while True:
        if RB0.value() == 1:
            RD0.on()
        else:
            RD0.off()
```

Se descartó el estilo `led = Pin("RD0", Pin.OUT)` (el de MicroPython) para evitar confusiones:

- No hay cadenas ni constructores: un pin mal escrito es un **nombre no definido** y el compilador lo rechaza.
- `pyxpic.periph.gpio` exporta **un nombre por pin de E/S del dispositivo** (según el Device Pack); importar uno que no existe es un error
  que lista los pines disponibles. Las patas de alimentación no se exportan.
- No hay objetos que se puedan crear en ejecución, pasar como argumento o guardar: cada `RD0` es el pin físico.

## API

| Llamada | Efecto |
|---|---|
| `RD0.output()` | Pin como salida (y lo pasa a digital si era analógico) |
| `RD0.input()` | Pin como entrada digital |
| `RD0.on()` / `RD0.off()` | Pone el latch en alto / bajo |
| `RD0.toggle()` | Invierte el latch (una sola instrucción de lectura-modificación-escritura) |
| `RD0.value()` | Lee el pin: `uint8`, 0 o 1 |
| `RD0.value(x)` | Escribe el pin: `x` es `uint8` o `bool`; distinto de 0 = alto. Sin parpadeos intermedios |

## Puertos completos: `PORTD`, `PORTB`... (#53)

Además de los pines sueltos se puede importar un puerto entero (`from pyxpic.periph.gpio import PORTD`). Es el mismo estilo: un nombre
predeclarado, sin constructores, validado contra el Device Pack. Un puerto que el dispositivo no tiene (`PORTZ`) es `PYP2074` y el mensaje lista los que sí.

```python
from pyxpic.device import PIC16F887
from pyxpic.periph.gpio import PORTB, PORTD

def main() -> None:
    PORTB.input()                 # los ocho pines de PORTB: entradas digitales
    PORTD.output()                # los ocho pines de PORTD: salidas
    while True:
        PORTD.write(PORTB.read())             # copia el byte entero
        PORTD.write(0x80, 0x80)               # con mascara: solo el bit 7
```

| Llamada | Efecto | Costo (PIC16F887) |
|---|---|---|
| `PORTD.output()` / `PORTD.input()` | Dirección de **todos** los pines del puerto y los pasa a digital | PORTD: 12 palabras en total en un programa que solo hace esto (los ocho pines uno a uno: 33). PORTB, con seis pines analógicos: 18 (uno a uno: 63) |
| `PORTD.read()` | El byte entero: `uint8` | `MOVF PORTD,W` (+ guardarlo) |
| `PORTD.write(x)` | Escribe el byte entero: `x` es `uint8` | `MOVLW`/`MOVWF PORTD`: 2 palabras con una constante |
| `PORTD.write(x, mask)` | Cambia solo los bits de `mask` (constante de 8 bits): `PORTD = (PORTD & ~mask) \| (x & mask)` | Con una constante, 10 palabras (lee, enmascara, une y escribe); con `mask = 0xFF` es un `write(x)` normal |

**Lo que hace `write(x, mask)`.** En el PIC16 no existe el registro `LATx`: leer `PORTx` da el *nivel de los pines*, no lo que se escribió (ver «Límites actuales»).
La escritura con máscara lee el puerto, así que un pin de salida cargado de modo que no alcance su nivel puede cambiar de valor. Si eso importa, escribe el byte entero
(`PORTD.write(x)`) desde una variable que lleves tú. La máscara debe ser una constante (`PYP2083`): lo que se toca se decide al compilar.

**Qué pines toca `output()`/`input()`.** Los pines de E/S que el dispositivo tiene en ese puerto: en el PIC16F876A, `PORTA` tiene RA0–RA5 y no se tocan los bits 6 y 7 de `TRISA`, que no existen.
Importar un puerto importa sus pines: `PORTD.output()` seguido de `RD0.on()` es válido, y los periféricos que toman un pin (`PYP2150`) se comprueban igual.

| Código | Regla |
|---|---|
| `PYP2074` | El puerto no existe en el dispositivo (lista los pines y los puertos disponibles) |
| `PYP2075` | `output()` del puerto completo cuando tiene un pin solo de entrada (`PORTE`, por `RE3`): configura los pines uno a uno |
| `PYP2079` / `PYP2081` | `write` sin `output()` en ningún punto del programa / `read` sin `input()` ni `output()` |
| `PYP2083` | La máscara de `write(x, mask)` no es una constante |
| `PYP2080` / `PYP2055` | Método inexistente (los de un puerto: `output`, `input`, `read`, `write`) / número de argumentos incorrecto |
| `PYP2009` | El mismo nombre se importa también de `pyxpic.regs`: el puerto ya trae `read` y `write`; para el latch o el `TRISx` usa los registros por su nombre |

**Probado** (`crates/pyxpic-pic14/tests/ports.rs`): el intérprete de la IR y el simulador del núcleo dejan el mismo valor en `PORTD`, la máscara da el resultado esperado,
los seis pines analógicos de `PORTB` pasan a digital, el código vuelve al banco 0, y el PIC16F876A (sin `ANSEL`, con `ADCON1`) también funciona. Solo en simulador.

## Comprobaciones del compilador

| Código | Regla |
|---|---|
| `PYP2074` | El pin no existe en el dispositivo (el mensaje lista los disponibles) |
| `PYP2078` | Se usa un pin sin importarlo |
| `PYP2075` | `output()` sobre un pin solo de entrada (RE3 en el PIC16F887) |
| `PYP2079` | `on/off/toggle/value(x)` sin que el pin se configure como salida en ningún punto del programa |
| `PYP2081` | `value()` sin que el pin se configure (ni `input()` ni `output()`) |
| `PYP2077` | Un pin usado como valor (`x = RD0`) |
| `PYP2080` / `PYP2055` | Método inexistente / número de argumentos incorrecto |
| `PYP2009` | Un pin choca con otra variable o función del mismo nombre |

La comprobación de configuración es sobre **todo el programa**, sin importar el orden (se puede configurar en otra función).
No analiza el orden de ejecución: llamar `RD0.on()` antes de `RD0.output()` compila.

## Qué hace el compilador por ti (PIC16F887)

- **Arranque:** pone en 0 el latch de cada puerto usado, porque tras el reset es indefinido (DS40001291H p.27). Así las salidas empiezan en bajo.
- **`output()` / `input()`:** si el pin tiene función analógica (`ANn`) limpia su bit de `ANSEL`/`ANSELH` (banco 3, `188h`/`189h`); sin esto los pines
  analógicos **leen 0 aunque haya señal**. Luego fija `TRISx` (banco 1) y **vuelve siempre al banco 0** (invariante de la ABI).
- El dispositivo se declara al comienzo del programa (`from pyxpic.device import PIC16F887`, ver `docs/frontend.md`): de ahí sale el pack con los pines y sus canales analógicos.
- Lo natural es configurar los pines en una función `@init_device`, que el arranque ejecuta antes de `main`.

## Límites actuales

- Solo puertos A–E y bits 0–7 (PIC16F88x). Las direcciones de los registros están fijas en el backend; pasarán al Device Pack (`registers.json`, #22).
- No hay pull-ups débiles del puerto B, drenador abierto, interrupción por cambio ni funciones alternas (PWM, UART...).
- **Sin retardos todavía** (`sleep_ms`): un `toggle()` en bucle conmuta a MHz. El módulo de tiempo es el siguiente paso.
- Lectura-modificación-escritura: `on/off/toggle` usan `BSF/BCF/XORWF` sobre `PORTx`, que en PIC16 leen el *nivel del pin* de todo el puerto. Con cargas que
  distorsionen el nivel de otros pines de salida del mismo puerto puede cambiarlos.

## Cómo se verifica

Pruebas del frontend (diagnósticos), del Device Pack (pines reales del PIC16F887) y **diferenciales**: el mismo programa en el intérprete de la IR y, compilado, en
el simulador PIC14; se comparan **los cambios de nivel de cada pin en orden**, no solo el estado final (`crates/pyxpic-pic14/tests/gpio.rs`). El simulador
del host no sustituye a Proteus ni al hardware.

## Ejemplo para Proteus: `examples/python/gpio/button_led.py`

```
pyxpic build examples/python/gpio/button_led.py -o examples/hex/button_led.hex
```

Montaje: PIC16F887; LED + resistencia de 330 Ω entre **RD0 (pin 19)** y GND; un **pulsador en RB0 (pin 33)** hacia +5 V con una resistencia de **10 kΩ a GND**
(o un `LOGIC STATE`). Program File: `examples/hex/button_led.hex`. Al pulsar, el LED se enciende; al soltar, se apaga. No depende del reloj.
Estado: **funciona en Proteus** (el usuario lo confirmó el 2026-11-23 con este montaje): es el primer programa escrito en `.py` que recorre todo
el compilador (frontend → IR → generador de código → HEX) y se ejecuta en el simulador. Además lo verifica el simulador del host. No se ha probado en hardware real.
