# Arquitectura de XC8 y plan de PyxPic para alinearse con ella

> **Cambio de rumbo (2026-12-14): el C y el ensamblador PIC-AS se compilan siempre con `xc8-cc` y `pic-as` de Microchip, instalados en el equipo.**
> `pyxpic` los ejecuta (`build`, `check`, `cpp`, `asm`, `link`, `objdump`) y muestra sus mensajes; ya no compila C ni ensamblador por su cuenta. Solo Python y BASIC se compilan con PyxPic.
> Este documento describe el compilador propio que se hizo antes: se conserva como referencia de cómo funciona XC8 y de lo que se probó, pero `pyxpic` ya no lo usa para C/ASM.

Fuente: guía del compilador XC8 4.00 (DS-50002737L, caps. 4, 5.3-5.15, 7), `xc8-cc -v` y `-S` sobre el 16F887. Complementa `docs/xc8-brechas.md`.
Objetivo: dejar de añadir casos sueltos y crecer sobre un modelo con las mismas piezas que XC8.

## 0. Principio rector: el compilador se parametriza por el dispositivo

XC8 no es un compilador generalista con una lista de chips: cada decisión sale de los datos del `.atpack` del dispositivo (`pic/dat/ini/<chip>.ini`, `cfgmap`, `cfgdata`, `include/proc/<chip>.h`). El `.ini` del 16F887 da, entre otros: `ARCH` (familia), `BANKS`, `BANKSIZE`, `BANKSELBITS`, `COMMON` (rangos espejados en todos los bancos), `RAMBANK` (rangos de RAM útil por banco), `PAGESIZE`, `PCBITS`, `ROMSIZE`, `EEPROM`, `CONFIG`, `IDLOC`, `FLASHTYPE`/`FLASH_*`, `ICD*RAM/ROM` (zonas que el depurador reserva) y `SFR=nombre,dirección,ancho`. 124 dispositivos solo en este paquete.

Consecuencias para el diseño (aplican a todas las fases):
- **Ninguna constante de dispositivo en el código.** Tamaño de banco, memoria común, páginas, bits de PC, pila de hardware, RAM reservada por el depurador y SFR salen del modelo del dispositivo. Las listas como `SUPPORTED_DEVICES` y las reglas por familia dentro del backend son deuda.
- **La familia decide la convención y los límites**, no un `if` disperso: baseline/PIC12, gama media, gama media mejorada (acceso lineal, FSR0/1, pila por software) y PIC18 (banco de acceso). Tamaños de puntero, saltos y llamadas (`PAGESEL`, `fcall`/`ljmp`), objeto-en-un-banco y registros temporales dependen de eso.
- **La verificación también es por dispositivo:** nombres de registros y bits contra `proc/<chip>.h`, configuración contra `cfgdata`, y la comparación con XC8 (F0) se corre por chip y por familia, no con un solo 16F887.
- **Un modelo único en Rust** (crate `pyxpic-dfp` ya lee el atpack) que el frontend, el análisis de punteros, el asignador de memoria, el ensamblador y el configurador consulten. Es la fase F-1 y precede a todo lo demás.

## 1. Cómo funciona XC8

### 1.1 Cadena (`xc8-cc -v`)
`driver` → `clang` (preprocesa y analiza, genera `.p1`) → `cgpic` (generador de código) → `aspic` (ensamblador) → `hlink` (enlazador) → `hexmate` (HEX) → `cromwell` (ELF/DWARF).

Dos hechos que cambian el planteamiento:

1. **El generador de código ve el programa entero.** La guía dice que las optimizaciones de C "se aplican a todo el programa, no módulo a módulo": análisis de todo el programa, banco de cada objeto, propagación de constantes, eliminación de variables y funciones sin uso y de retornos que nadie lee. Es decir, XC8 también "enlaza" a nivel de representación intermedia, igual que PyxPic. **La diferencia de enlazador no explica las brechas.**
2. **Después del código hay una capa de secciones (psects) y reubicación.** `aspic` produce objetos con psects y `hlink` los coloca en clases de memoria (`-Aclase=bajo-alto`, `-Ppsect=clase`) y resuelve direcciones. Por eso los datos iniciales pueden contener direcciones ("link-time"), y por eso el generador solo sabe el banco de cada objeto, no su dirección exacta.

### 1.2 Análisis de todo el programa (lo que de verdad lo distingue)
| Mecanismo | Qué hace | Efecto observado |
|---|---|---|
| Grafo de llamadas | Sabe qué funciones pueden estar activas a la vez | Las variables locales y parámetros (pila compilada, `cstack`) se solapan si las funciones no coinciden |
| Grafo de referencias de punteros | Anota todos los destinos de cada puntero | Tamaño del puntero según destinos: 1 byte (hasta 2 bancos contiguos), 2 bytes, o mixto con bit de espacio; un solo destino se sustituye por acceso directo |
| Funciones "buddy" | Funciones alcanzables por el mismo puntero | Sus parámetros se alinean en la misma dirección |
| Punteros a función | En gama media son 1 byte: desplazamiento en `fptable` (saltos); `fpbase` es el bucle del puntero nulo | `fcall _pick` + `fcall fptable` |
| Eliminación | Variables, funciones y retornos sin uso | No ocupan RAM ni código |
| Inicialización de datos | Todo objeto inicializado es una imagen `retlw` en psect `idata*` de ROM, copiada por `cinit` con bucles; direcciones resueltas al enlazar; "asignado antes de leído" = no se borra | Sin código por variable en el arranque |
| Arranque generado | No hay `crt0` fijo: se genera según el programa | Solo lo necesario |

### 1.3 Convención de llamada (pila compilada)
- Primer parámetro de 1 byte en **W**; el resto en memoria de parámetros `?_f`, en el orden del prototipo (mismo banco).
- Retorno de 1 byte en W; mayor, **en la zona de parámetros** (`?_f`), que ya no se necesita.
- Un `struct` por valor es solo un bloque de bytes con esa convención: el que llama copia a `f@p`, la función deja el resultado en `?_f`. Sin punteros ocultos.
- Reentrante: pila por software con FSR1 y registros `btemp`, solo si se pide.

### 1.4 Memoria
- Clases por dispositivo (`COMMON`, `BANKn`, lineal en gama media mejorada); el generador conoce el banco, el enlazador la dirección.
- Un objeto de gama media (no mejorada) debe caber entero en un banco; en la mejorada puede abarcar bancos con acceso lineal.
- Constantes `const` van a ROM; si sobra RAM, algunas se copian a RAM por velocidad.

## 2. Dónde está PyxPic

| Pieza XC8 | PyxPic hoy | Estado |
|---|---|---|
| Enlace a nivel de IR, todo el programa | `pyxpic-ir/object.rs`, asignación tras enlazar | Equivalente |
| Solapamiento de locales | Existe (#26, `used_arrays`, temporales) | Parcial: sin grafo de buddies |
| Eliminación de sin uso | Funciones/arreglos sí; retornos y escalares globales, no | Parcial |
| Análisis de destinos de punteros | **No existe**: punteros de 16 bits siempre | Brecha principal |
| Pila compilada W + `?_f`, retorno en zona de parámetros | IR con parámetros escalares y retorno escalar | Brecha |
| Aggregates (struct, arrays >1 byte) por la convención | Desazúcar en el frontend (puntero oculto + copia) | Parche |
| Datos iniciales con direcciones | Solo valores numéricos; punteros con `__init_ptrs` en ejecución | Parche |
| Imagen `idata` + `cinit` con bucles | Arranque con `MOVLW/MOVWF` por variable | Más código y arranque más lento |
| Clases/psects de memoria | Reglas del backend, no datos del dispositivo | Brecha |
| Puntero a función (1 byte, `fptable`) | `init_funcs`, tabla propia | Similar, sin buddies |
| `.map` | Falta (anotado en TASKS) | Brecha |

Diagnóstico: los casos del #102 y #112 salieron como desazúcar en el frontend porque **la IR no sabe expresar un bloque de bytes ni una dirección simbólica**. Ese es el cuello de botella, no el enlazador.

## 3. Plan por fases (cada una cierra con pruebas diferenciales contra `xc8-cc`)

**F-1. Modelo de dispositivo único** (ver sección 0): estructura `Device` con familia, bancos, común, RAM útil, páginas, pila, SFR y reservas, construida del atpack/Device Pack; los consumidores dejan de tener constantes propias. Se mide con un chip por familia disponible (12F675, 16F628A, 16F887, un 16F1xxx, un PIC18).

**F0. Medir.** Corpus de programas pequeños; script que compila con XC8 y PyxPic y compara palabras de código, RAM y tabla de símbolos. Es el tablero que dice si una fase mejoró algo.

**F1. IR con valores simbólicos y bloques.**
- Valores iniciales de globales y arreglos: número | `&objeto + desplazamiento` | `&función`.
- Parámetros y retornos de tipo bloque (N bytes). Con esto el struct por valor y los arreglos de >1 byte dejan de ser desazúcar.
- Resultado: se elimina `__init_ptrs`, se simplifica `call_sret` y se desbloquea el #112.

**F2. Datos iniciales como XC8.** Imagen en ROM + rutina de copia con bucle, generada según lo que haya; "asignado antes de leído" no se borra. Reduce código de arranque y quita la dependencia de la ejecución previa a `main`.

**F3. Convención de llamada.** Primer parámetro de 1 byte en W; resto en `?_f`; retorno en la zona de parámetros. Prerrequisito: grafo de llamadas con buddies para punteros a función. Ahorra RAM y código en cada llamada.

**F4. Análisis de destinos de punteros.** Grafo de referencias; tamaño 1 byte cuando todos los destinos caben en la ventana de 2 bancos; sustitución de punteros de un solo destino. Es la mayor ganancia de tamaño en código con punteros y arreglos, y obliga a que `PtrPtr`/`Ptr` dejen de ser tipos fijos de 16 bits y pasen a ser una clase decidida al enlazar.

**F5. Memoria como datos** (el modelo de F-1 ya existe; aquí se usa para asignar). Clases (`COMMON`, `BANKn`, lineal) leídas del `.ini`/`cfgmap` del atpack, con restricción "un objeto cabe en un banco" para gama media. Eliminar listas como `SUPPORTED_DEVICES`. Salida `.map`.

**F6. Resto.** Eliminación de retornos sin uso, constantes en RAM sobrante, compatibilidad con objetos de otras herramientas (#105).

## 4. Orden y criterio
- Orden recomendado: F-1 → F0 → F1 → F2 → F4 → F3 → F5 → F6. F1 va primero porque cada fase siguiente depende de poder expresar bloques y direcciones.
- Nada se acepta sin una comparación con XC8 en F0: si PyxPic produce más código o RAM que XC8 en el corpus, la fase no está cerrada.
- Lo ya hecho (#100/#102) se mantiene como comportamiento correcto; las fases lo reemplazan por debajo sin cambiar lo que el usuario ve.

## 5. Inventario de F-1 (2026-12-10): datos de dispositivo en el código

**Ya viene del Device Pack** (`pyxpic-device`: `Memory`, `DeviceInfo`; `codegen::Options`): palabras de programa, rangos GPR (`ram`), zona común (`common`), `abi_base`, registros por nombre, canales analógicos, calibración OSCCAL, ciclos por instrucción, configuración. El `Memory` del pack ya tiene `banks`, `bank_size`, `stack_levels`, `reset_vector`, `interrupt_vector` y `bank_select`.

**Todavía escrito a mano en el backend** (`crates/pyxpic-pic14/src/codegen.rs` salvo indicación):
| Dato | Dónde | Debe venir de |
|---|---|---|
| Tamaño de página `PAGE_WORDS = 2048` y máscaras `0x7FF`/`0x800` | l.54, 702-706, 2048-2051, 2088 | `PAGESIZE` del `.ini`; **no está** en el modelo del pack ni lo lee `pyxpic-dfp` |
| Banco de 0x80 bytes y 4 bancos (`>>7 & 3`, `& 0x7F`, `z > 0x1FF`, `a >> 7 != z >> 7`) | l.963, 1329, 1813, 2250, 3618 | `BANKSIZE`, `BANKS`, `BANKSELBITS` (el pack ya trae `banks`/`bank_size`, el backend no los usa) |
| `SUPPORTED_DEVICES` (7 nombres) y `is_supported` | l.204-215, 1801 | Que el backend acepte la familia `ARCH=PIC14` con los datos completos |
| Restricción de periféricos con `== "PIC16F887"` y `device_limits` | l.219, 1560 | Los periféricos del pack (`DeviceInfo.peripherals`) |
| Límite de configuración `< 0x2000` | l.2142 | `CONFIG`/`IDLOC` del `.ini` |
| Valores por defecto del 16F887 (`Options::default`, `builtin_registers`, `builtin_analog_pins`) | l.155-200 | Solo para pruebas; el resto debe exigir pack |
| Comparadores y ADC "todo digital" fijos (`CMCON=0x07`, `ADCON1=0x06`) | l.207-210 | `cfgdata`/datos del chip, o por periférico del pack |

**Falta en el modelo** (no existe en `pyxpic-device` ni en `pyxpic-dfp`): `ARCH`/familia explícita como enumeración, `PAGESIZE`, `PCBITS`, `BANKSELBITS`, `FLASHTYPE`, `ICD*RAM/ROM` (reserva del depurador), `CONFIG`/`IDLOC` como rangos.

**Límite de familia:** el backend es solo `PIC14` (gama media clásica). Gama media mejorada (16F1xxx), baseline y PIC18 tienen otro conjunto de instrucciones, otra pila y otro direccionamiento: no son un cambio de constantes sino backends nuevos. F-1 prepara los datos; esos backends vienen después de F1-F4.

**Corrección (verificada con los `.ini` del paquete).** Los 113 chips `ARCH=PIC14` tienen `PAGESIZE=0x800` y `BANKSIZE=0x80`; solo cambia `BANKS` (99 con 4 bancos, 14 con 2). La página y el banco los fija la codificación de instrucciones: son constantes de la familia, no datos del chip, y pueden quedarse como constantes del backend PIC14 (los PIC12 baseline usan `0x200`/`0x20` y necesitan otro backend). Las dos primeras filas de la tabla no son deuda.

**La deuda real por dispositivo** es lo que decide qué chip se acepta y cómo arranca: `SUPPORTED_DEVICES`, la restricción de periféricos por nombre y la puesta en digital de los pines (`CMCON`/`ADCON1`/`ANSEL`).

**Barrido (2026-12-10).** `device from-dfp` genera un pack válido para los 113 PIC14 del `.atpack` 1.9.176; fallan solo los 9 baseline. El bloqueo para compilar no son los datos sino el backend: `SUPPORTED_DEVICES`.

`digitize` (codegen) ya decide por los registros del pack, pero solo cubre `ANSEL`/`ANSELH`, `ADCON1` y `CMCON`. En los `.ini` PIC14 hay además `ANSELA`…`ANSELE` (22 chips): al abrir la lista, hoy escribiría `ADCON1` y **dejaría los pines analógicos**. También `ADCON1=0x06` supone una disposición de `PCFG` que no es igual en todos, y hay 6 chips sin registro analógico donde `digitize` fallaría al no hallar `CMCON`.

**Primer paso concreto:** (1) puesta en digital por conjunto de registros: `ANSELx` por puerto, `ANSEL/ANSELH`, `ADCON1` con el valor "todo digital" de cada chip, comparadores y "ninguno"; (2) solo entonces aceptar por datos en lugar de la lista, con una prueba que compile un blink para los 113 y compruebe en el arranque que cada pin usado queda digital.

### Avance 2026-12-10: puesta en digital y apertura a los PIC14

Hecho (`crates/pyxpic-cli/tests/digital.rs`, con el `.atpack` 1.9.176): la puesta en digital sale de los registros del pack (`ANSELx`, `ANSEL0/1`, `ANSEL/ANSELH`, `PCFG` de `ADCON1`, `CMCON`), incluidos los pines de comparador sin canal `ANn` (fallaba en el 12F629 y 16F630). El backend acepta cualquier pack de núcleo `pic14`. De 113 PIC14 compilan 81 y todos dejan digitales sus pines (simulado en modo solo núcleo; **no probado en hardware**).

Pendientes (32), anotados en la prueba:
- 23 sin memoria común (16F72-74, 818/819, 870-874A y LF): el backend necesita un bloque de ABI visible desde todos los bancos.
- 8 con nombres de `FOSC` que `CLOCK` no conoce (16F707, 720/721, 753 y variantes).
- PIC16F639: pines del receptor analógico.

El barrido anterior decía que los 113 generaban un pack "válido": solo generaba, no cargaba. La prueba nueva carga cada pack.

Límites de esos 81: se probaron con cristal. Con oscilador interno, 66 chips del paquete dan error porque `CLOCK` no conoce sus nombres de `FOSC` (algunos además no tienen oscilador interno) y los 16F610/616 fallan con `--emit asm` (`8MHZ`). La UART queda restringida a 16F887, 16F628A y 16F876A.

### Avance 2026-12-10: PIC sin zona común

- La causa anotada arriba era parcial. De los 23, 11 (16F72, 818, 819, 870-872 y LF) **sí** tienen zona común según el `.ini`: el generador la deducía mal del EDC. Ahora manda `COMMON=`.
- Los otros 12 (16F73, 74, 873, 874, 873A, 874A y LF) no la tienen. El pack lo declara con `common.mirrors: []` y `mirrored` (RAM de otro banco). El backend pone su bloque en 70h-7Fh del banco 0, reserva F0h-FFh y el prólogo de la interrupción pasa al banco 0 antes de guardar `STATUS` (`crates/pyxpic-pic14/tests/no_common.rs`).
- Compilan 104 de 113. Quedan 8 por nombres de `FOSC` y el 16F639. Todo simulado; **sin probar en hardware**. El prólogo coincide con el que genera `xc8-cc -S` para un 16F873A (`movwf saved_w; swapf status,w; bcf status,5; bcf status,6; movwf ...`). XC8 solo reserva `7Eh-7Fh` en ambos bancos; PyxPic reserva 16 bytes en cada uno y desperdicia 15 en el banco 1 (mejora pendiente).
