# Generador de código PIC14 (`pyxpic-pic14::codegen`)

**Estado: primer corte implementado.** IR tipada → instrucciones PIC14 nativas → Intel HEX. Todo corre en el host; el MCU solo
ejecuta las instrucciones generadas (sin intérprete ni VM). Reglas de la ABI: `docs/abi-pic14.md`.

```
pyxpic build programa.py -o salida.hex [--listing] [--device devices/pic16f887]
```

## Qué soporta

- Tipos `uint8`, `int8`, `bool`, `uint16`, `int16`, `uint32`, `int32` (#32). Little-endian, aritmética modular.
- `+ - & | ^ ~`, negación, `not`, comparaciones (con y sin signo, 8, 16 y 32 bits), desplazamientos por **constante**, conversiones.
- `if/elif/else`, `while`, `for range`, `break/continue`, `and/or/not` con cortocircuito.
- Funciones con argumentos y retorno (8, 16 y 32 bits), globales inicializados en el arranque, `@interrupt` con guardado de contexto.
- Pines: `RD0.output()/input()/on()/off()/toggle()/value()` (limpia `ANSEL`/`ANSELH`, fija `TRISx`, vuelve al banco 0).
- Programas con `main()`; solo se compilan las funciones alcanzables desde `main` o la ISR.

## Cómo está generado

| Aspecto | Decisión |
|---|---|
| Memoria | Toda la RAM de propósito general del dispositivo (en el PIC16F887, 352 bytes: `20h–6Fh`, `A0h–EFh`, `110h–16Fh`, `190h–1EFh`): globales y arreglos con sus bytes propios; parámetros, locales y temporales solapados. Ver «Bancos de datos» y «Solapamiento» |
| Zona común `70h–7Fh` | `70h W_TEMP`, `71h STATUS_TEMP`, `72h PCLATH_TEMP`; `74h–77h` temporales del contexto principal, `78h–7Bh` de la ISR; `7Ch`/`7Dh` byte alto del retorno de 16 bits (principal/ISR) |
| Llamada | Argumentos a las posiciones del llamado, `CALL`, retorno en W (byte 0), `RETV` (byte 1) y, con 32 bits, dos bytes de RAM del contexto (bytes 2 y 3) |
| Comparaciones | `SUBWF`/`SUBLW` y bit C; con signo se invierte el bit 7 (`XORLW 0x80`); varios bytes: de arriba abajo, el primer byte que difiere decide |
| Arranque | `0000h: GOTO startup`; `startup` inicializa las variables globales (la RAM no está definida tras el reset; las constantes `Const` no ocupan RAM), pone a 0 los latches de los puertos usados, llama a la función `@init_device` (si existe), luego a `main`, y duerme |
| Parámetros del dispositivo | RAM de cada banco, tamaño de programa y direcciones de CONFIG vienen del Device Pack (`Options`); el backend comprueba además que el dispositivo declarado coincida |
| Interrupción | `0004h: GOTO isr` (o `RETFIE` si no hay ISR); prólogo/epílogo del ejemplo 14-1 del datasheet (p.219) |
| Configuración | `CONFIG1 = 20D4h`, `CONFIG2 = 3FFFh` (INTOSCIO, WDT apagado, MCLR interno). TODO: tomarlos del Device Pack |

## Límites actuales (el compilador los rechaza con un error claro)

- Solo genera código para el **PIC16F887**: el mapa de registros (PORTx, TRISx, ANSEL) está fijo en el backend (#22). Con otro dispositivo, o si el programa declara uno distinto del compilado, da un error en vez de código equivocado.
- Enteros de 64 bits, y valores de retorno de más de 32 bits.

## Solapamiento de locales y temporales (#26)

Sin pila de datos ni recursión, al compilar se sabe qué valores pueden estar vivos a la vez (`overlay.rs`); los demás comparten bytes.

- Dentro de una función, por el análisis de vida de la IR. El destino de una instrucción no comparte con sus operandos.
- Entre funciones: lo que el llamador necesita después de la llamada, y los argumentos mientras se copian, no comparten con nada de la función llamada ni de las que ella llama.
- Lo del programa principal nunca comparte con lo de la interrupción.
- Tienen bytes propios: globales, arreglos, los locales de las funciones en ensamblador, el espacio de trabajo (esperas y rutinas) y una local que se lee antes de escribirse.

El intérprete de la IR no solapa nada y sirve de referencia. `Options { overlay: false }` lo desactiva para comparar (no hay opción en la línea de comandos). Medido: `examples/c/dino.c` pasa de 343 a 114 bytes y `examples/python/i2c/dino.py` de 124 a 34; el código también baja, porque hay menos cambios de banco.

## Bancos de datos

- El banco 0 se llena primero. Si todo cabe en él, el código es el mismo que sin bancos.
- El código corre siempre con `RP1:RP0 = 00` e `IRP = 0`. Cada acceso directo a otro banco se rodea de `BSF`/`BCF STATUS,RPx` (+2 palabras y +2 ciclos en el banco 1 o 2; +4 en el 3). No alteran `W` ni las banderas.
- Si un salto condicional precede a ese acceso, se convierte en saltos con `GOTO` para que el banco se restaure por los dos caminos.
- Los arreglos usan `FSR`; en los bancos 2 y 3 se pone `IRP = 1` solo durante el acceso a `INDF`. Una variable o un arreglo no se parte entre bancos: el bloque más grande es de 96 bytes.
- Se quedan en el banco 0: los contadores de las esperas (su duración sigue exacta), el espacio de trabajo de `*`, `//`, `%` y de los retornos de 32 bits, y lo que nombra el ensamblador en línea (que no cambia de banco).
- Los costos en ciclos documentados en otras páginas son con los datos en el banco 0; en otro banco cada acceso suma lo indicado arriba, y las operaciones con saltos pueden dejar de ser de tiempo constante.
- Más de 2048 palabras: no se maneja PCLATH.
- Acceso a pines (`pyxpic.periph.gpio`, ver `docs/sdk-gpio.md`) solo en los puertos A–E; sin retardos (`sleep_ms`) todavía.

## Cómo se verifica

`crates/pyxpic-pic14/tests/codegen.rs`: pruebas **diferenciales**. El mismo programa se ejecuta en el intérprete de referencia de la IR
(el oráculo) y, ya compilado, en el simulador del núcleo PIC14; los globales finales deben coincidir.

- Más de 3 000 casos de `+ - & | ^` y más de 4 000 de comparaciones, en `uint8/int8/uint16/int16`, con operandos límite y aleatorios (semilla fija).
- Constantes en cualquier operando, desplazamientos, conversiones, bucles, llamadas anidadas, cortocircuito.
- **Una interrupción inyectada tras cada instrucción posible de `main`** no altera su resultado (verifica el guardado de W, STATUS y PCLATH).

El simulador es del host y no modela periféricos; **no sustituye a Proteus ni al hardware**.

## Acceso indirecto (punteros)

La IR tiene `AddrOf { dst, target }` (la dirección de datos de 9 bits de una global, una local o un arreglo, en un `u16`), `Load { dst, ptr }` y `Store { ptr, value }` (`ptr` es `u16`; lee o escribe el ancho del dato, byte bajo primero, sin comprobar rango). El backend los emite con `FSR`/`INDF`: `FSR` = byte bajo, `IRP` = bit 8 (puesto solo durante el acceso y borrado después, como en los arreglos), `INCF FSR` entre bytes. Una interrupción que los use guarda y restaura `FSR`. Una local cuya dirección se toma (`opt::escaped`) se queda con su byte (no comparte RAM, #26) y el optimizador no la propaga ni la quita. El intérprete de referencia da direcciones virtuales a globales y arreglos (no a locales).
