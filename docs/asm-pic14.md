# Ensamblador PIC14 (`pyxpic asm`): sintaxis de MPLAB XC8 PIC Assembler

> **Cambio de rumbo (2026-12-14): el C y el ensamblador PIC-AS se compilan siempre con `xc8-cc` y `pic-as` de Microchip, instalados en el equipo.**
> `pyxpic` los ejecuta (`build`, `check`, `cpp`, `asm`, `link`, `objdump`) y muestra sus mensajes; ya no compila C ni ensamblador por su cuenta. Solo Python y BASIC se compilan con PyxPic.
> Este documento describe el compilador propio que se hizo antes: se conserva como referencia de cómo funciona XC8 y de lo que se probó, pero `pyxpic` ya no lo usa para C/ASM.

## Desensamblado como fuente

En PIC16F887, `CONFIG IDLOC0 = 0x41` hasta `IDLOC3` emiten identificadores opcionales en `0x2000..0x2003`. El datasheet DS40001291H §14.8 indica que solo se usan sus siete bits menos significativos. Como PIC-AS, PyxPic trunca valores positivos fuera de la máscara `0x7F` y emite `ASMW001`; rechaza identificadores repetidos y nombres desconocidos. No emite IDLOC si no se solicitan. Son independientes de CONFIG1/CONFIG2 y no son registros de identificación del dispositivo.

`pyxpic disasm firmware.hex --pic-as -mcpu=16F887` escribe en la salida estándar instrucciones en sintaxis PIC-AS, con `PROCESSOR`, `PSECT` absoluto y `ORG` para conservar direcciones. El Device Pack permite identificar los vectores y emitir las palabras de configuración conocidas como `CONFIG CONFIGn = valor`. Las palabras no reconocidas o con codificaciones alternativas se conservan como `DW`; otras direcciones fuera de la memoria de programa se muestran como datos de zona especial. `--devices-dir` permite localizar Device Packs. Sin `-mcpu`, no se presupone un dispositivo y las zonas especiales se representan con `DW`. El formato sin `--pic-as` conserva el listado anterior.

El HEX no contiene nombres, tipos ni una separación fiable entre código y datos: la salida numérica no recupera el programa original. Se rotulan los vectores conocidos, pero los saltos y registros se mantienen numéricos porque la página y el banco dependen del estado en ejecución. Al reensamblar, `pyxpic asm` emite todas las palabras CONFIG si se declara alguna (como PIC-AS), aunque el HEX original solo tuviera una; compare las regiones relevantes.

La prueba automatizada reensambla con `pyxpic asm` una imagen con direcciones dispersas y CONFIG. Además, se contrastó una imagen pequeña con vectores y ambas palabras CONFIG mediante PIC-AS 4.00 y el DFP oficial PIC16Fxxx 1.9.176: el HEX coincidió. Esta prueba no demuestra compatibilidad de todas las instrucciones, datos o zonas especiales. PIC-AS emitió un aviso sobre bits reservados de CONFIG2. Para ejecutar el ensamblador oficial se necesita el DFP correspondiente mediante `-mdfp`; no es una dependencia de PyxPic.

Para PIC16F887 se reconoce `CONFIG WRT = 256`, nombre del DFP que protege las primeras 256 palabras. No debe confundirse con el literal hexadecimal `0x100`: al no ser un nombre, se trata como número. Por ejemplo, `256` produce CONFIG2 `0x3DFF`, pero `0x100` produce `0x39FF`. Los números negativos se rechazan. Un número que exceda el campo o la palabra completa se trunca y genera `warning[ASMW001]` con el valor aplicado.

Igual que PIC-AS, declarar un ajuste o una palabra CONFIG hace que se emitan **todas** las palabras de configuración del dispositivo, las no mencionadas con su valor por defecto; sin ninguna declaración no se emite ninguna, y `IDLOC` por sí solo no las arrastra. Esto cambia el contenido del HEX y debe tenerse en cuenta al programar fusibles.

**Estado: implementación parcial.** `pyxpic asm` ensambla un subconjunto de la sintaxis de `pic-as` para PIC16 clásico (MPLAB XC8 PIC Assembler, guía DS50002974F, cap. 4 y 5). No se garantiza compatibilidad completa: las directivas pendientes y las diferencias deben comprobarse con PIC-AS real. Es la base del ensamblador en línea ([asm-inline.md](asm-inline.md)).
Verificado: el blink escrito en PIC-AS (`examples/asm/gpio/blink_rd0.s`) produce **byte por byte** el mismo `.hex` que se probó en Proteus,
y las 16 008 instrucciones válidas sobreviven a desensamblar y volver a ensamblar.

### Comparación con XC8 PIC-AS

Se comparó `examples/asm/gpio/blink_rd0.s` con PIC-AS 4.00 y el DFP oficial PIC16Fxxx 1.9.176: ambos ensambladores produjeron la misma imagen, incluidas CONFIG1 y CONFIG2. Para repetir la prueba automatizada, indicar `PYXPIC_TEST_PIC_AS` con la ruta de `pic-as.exe` y `PYXPIC_TEST_XC8_DFP` con la carpeta `xc8` del DFP; ejecutar `cargo test -p pyxpic-cli --test cli pic_as_blink_matches_native_assembler_when_xc8_and_dfp_are_configured -- --nocapture`. Si faltan ambas variables la comparación se omite. Para un archivo `.s` con `#include`, el comando oficial necesita `-xassembler-with-cpp`; el DFP se indica con `-mdfp`. Esta prueba no certifica todas las directivas ni todos los valores de configuración.

```
pyxpic asm blink_rd0.s -Wl,-presetVec=0h,-pintentry=4h -o blink_rd0.hex [--listing]
```

| Opción | Significado |
|---|---|
| `-mcpu=16F887` o `--device PIC16F887` | Dispositivo. Si falta se toma de la directiva `PROCESSOR`. Es necesario para `#include <xc.inc>` y `CONFIG` |
| `-Wl,-pNOMBRE=dir[,sig...]` | Opción del enlazador: coloca el psect `NOMBRE` en `dir` (los `sig` van a continuación). Se admiten varias, separadas por comas |
| `-Wl,--fixupoverflow=ignore\|warn\|lstwarn` / `error` | Por omisión los operandos que no caben se **truncan** (es lo que hace `pic-as` 4.00); con `error` son un error |
| `-o`, `--listing`, `--devices-dir` | Salida, listado con direcciones y dónde buscar los Device Packs |

## Qué cubre

```asm
; comentario    // otro    /* otro */
PROCESSOR 16F887
#include <xc.inc>                       ; registros, campos y psects del dispositivo

CONFIG FOSC = INTRC_NOCLKOUT, WDTE = OFF, MCLRE = OFF

PSECT udata_bank0                       ; datos: la clase BANK0 reparte las direcciones
counter: DS 1

PSECT resetVec,class=CODE,delta=2       ; codigo: lo coloca -presetVec=0h
    goto main

PSECT code
main:                                   ; las etiquetas SIEMPRE llevan ':'
    BANKSEL TRISD                       ; 2 palabras (RP1 y RP0) con 4 bancos; 1 (solo RP0) con 2 bancos
    bcf BANKMASK(TRISD),TRISD_TRISD0_POSN
    bcf STATUS,STATUS_RP0_POSN
    movf counter,w                      ; destino w o f (tambien 0 o 1; sin destino es f)
    btfss RB5                           ; RB5 es una macro de xc.inc: PORTB,5
    goto $+2
    return
```

### Sentencias, números y expresiones

- Formato `etiqueta: mnemónico operandos ; comentario`; mnemónicos y directivas **sin distinguir mayúsculas**, símbolos **sí**. Sin restricciones de columna.
- Comentarios `;`, `//` y `/* */`.
- **Números**: decimal por defecto; `0x1F` o `1Fh` (hexadecimal, con dígito inicial: `0FFh`); `101B` (binario, la `B` en mayúscula); `17o`/`17q` (octal); `10d`; `'A'`.
  `0b101` (binario) y `$1F` (hexadecimal) también valen. `10d` se acepta aquí, pero PIC-AS lo rechaza.
- **Expresiones**: la precedencia de PIC-AS, medida contra XC8: se evalúan **de izquierda a derecha**, salvo que el operando derecho de `+` y `-` resuelve antes sus `*`, `/` y `mod` (`5 + 1 * 2` vale 7; `2 + 3 << 1` vale 10). Operadores
  `+ - * / mod & | ^ << >> = <> < > <= >=` y en palabra (`and shl shr eq ne gt ge lt le not`), más `low high highword`. `$` es la dirección actual.
- **Destino** de las instrucciones de byte: `,w` o `,f`, o `,0` o `,1`; si se omite es `f`.
- **Operandos que no caben**: `f` son 7 bits y `CALL`/`GOTO` 11. Un registro de otro banco da `ASM004` salvo que se enmascare con `BANKMASK(símbolo)` tras
  `BANKSEL`; una etiqueta lejana, con `PAGEMASK(etiqueta)` tras `PAGESEL`, o con `fcall`/`ljmp`, que lo hacen todo. Con `--fixupoverflow=ignore` se trunca.

### Directivas

| Directiva | Estado |
|---|---|
| `PROCESSOR`, `PSECT`, `ORG`, `ALIGN`, `DB`, `DW`, `DS`, `EQU`, `SET`, `GLOBAL`/`PUBLIC`, `END` | ✅ |
| `CONFIG ajuste = valor[, ...]` y `CONFIG CONFIGn = valor` | ✅ (nombres del Device Pack, ver abajo) |
| `BANKSEL`, `BANKISEL`, `PAGESEL`, `fcall`, `ljmp` | ✅ (`BCF`/`BSF` de `STATUS` y `PCLATH` en el orden de PIC-AS; `fcall` y `ljmp` vuelven a seleccionar la página actual; en ellos `$` es la dirección del `CALL`/`GOTO`). **Su tamaño depende del PIC, como en `pic-as` 4.00:** `BANKSEL` son 2 palabras con 4 bancos (RP1 y RP0) y 1 con 2 bancos; `BANKISEL` es 1 palabra (IRP) y 0 con 2 bancos; `PAGESEL` es 0 palabras si el programa cabe en 2048, 1 con dos páginas (`PCLATH<3>`) y 2 con cuatro; `fcall`/`ljmp` son 1 palabra, 3 o 5 en esos mismos casos. Los bancos y el tamaño salen del Device Pack (`BANKS` y `ROMSIZE` del `.ini` de XC8) |
| `IF`, `ELSIF`, `ELSE`, `ENDIF`; `#include <xc.inc>`, `#define NOMBRE valor`, `#define F(a,b) cuerpo` (con `#a`, `a##b` y `...`/`__VA_ARGS__`, como el preprocesador de C), `#undef`, `#ifdef`, `#ifndef`, `#if defined(X)`, `#else`, `#endif` | ✅ (**`ELSIF` no lo admite PIC-AS 4.00**) |
| `LIST`, `TITLE`, `NOLIST`, `FNCALL`, `ASMOPT`..., directivas de listado y de grafo de llamadas | ✅ se aceptan sin efecto |
| `MACRO`/`ENDM`, `LOCAL`, `REPT`, `IRP`, `IRPC`, `RADIX` | ✅ ver «Macros» |
| `DDW`, `DQW` | ✅ 4 u 8 bytes por valor = 2 o 4 palabras, la menos significativa primero (`DDW 0x12341234` da `1234 1234`); una palabra que no quepa en 14 bits es `ASM004` (pic-as la escribe entera en el `.hex`) |
| `DABS espacio,direccion,bytes[,simbolo]` | ✅ reserva memoria que el enlazador salta; en el espacio 0 la dirección y el tamaño van en bytes (`DABS 0,0x10,4` aparta las palabras 8 y 9); el símbolo vale la dirección dada. Como en pic-as, no se comprueba el choque con un psect `abs` |
| `MESSG "texto"` | ✅ nota informativa (`note[ASMI001]`; en pic-as «advisory (2066)»), sin código |
| `DLABS` | error `ASM002`: necesita direccionamiento lineal (PIC16F1xxx, PIC18); pic-as también lo rechaza en el PIC16 clásico |
| `EXTRN`, `EXITM`, el flag `bit` de `PSECT` | ⏳ error `ASM008` explícito (#104) |

`DB`/`DW` en la memoria de programa escriben **una palabra por valor** (con `delta=2`, el byte alto en cero), como indica la guía.

### Macros

La expansión es **textual**, antes de ensamblar, y las líneas expandidas llevan el número de la línea de la invocación (un error dentro de una macro apunta a donde se la usa; el listado
muestra las palabras generadas bajo esa línea).

```asm
loadPort MACRO port,value        ; nombre MACRO parametros (sin ':')
    movlw value
    movwf PORT&port              ; '&' concatena: loadPort B,0x55 -> movwf PORTB (por eso el AND de bits se escribe 'and')
ENDM

down MACRO count
    LOCAL more                   ; un nombre unico (??0001, ??0002...) en cada expansion
more:
    decfsz count,f
    goto more
ENDM

    loadPort B,0x55
    down 0x20
    down 0x21                    ; sin etiquetas repetidas
    ld <0x20,w>                  ; <...> mete comas en un argumento: movf 0x20,w
REPT 3                           ; repite el bloque 3 veces (constante, hasta 4096)
    nop
ENDM
IRP number,1Ah,2Bh               ; una vez por valor
    DW number
ENDM
IRPC char,ABC                    ; una vez por caracter: DB 'A', 'B', 'C'
    DB 'char'
ENDM
RADIX hex                        ; dec, hex u oct: base de los numeros sin sufijo
```

- Una macro admite otras macros, `REPT`/`IRP`/`IRPC` anidados y `IF`/`ELSE`; una macro que se llama a sí misma sin fin se corta a los 32 niveles.
- Faltar argumentos los deja vacíos; pasar de más es un error. El nombre de una macro no puede ser un mnemónico ni una directiva.
- Un parámetro se sustituye también dentro de comillas (`'char'`), como en la guía.
- `EXITM` no se admite: la expansión no conoce las condiciones del ensamblado; usa `IF`/`ELSE` en la macro.
- `DDW`/`DQW`/`DABS` se midieron con `pic-as` 4.00 (`tools/probe_as.py`) porque la guía no fija cómo se reparten en palabras de 14 bits.
- Dentro de una `@asm_function` no hay macros: el cuerpo es una sola función con las reglas de [asm-inline.md](asm-inline.md).

### `PSECT` y el mini-enlazador

pic-as no pone el código donde se escribe: cada `PSECT` lo coloca el enlazador. PyxPic imita las reglas **medidas contra PIC-AS 4.00** (#94):

1. **`abs`**: el psect empieza en la dirección 0 y `ORG` es una dirección absoluta (el uso clásico para vectores).
2. **`-pNOMBRE=dir[,sig...]`** lo fija en `dir`. **Ningún psect tiene posición por omisión**, tampoco `reset_vec`: sin `-p` queda al final de la memoria y el programa no arranca por él (aviso `ASMW002`). Para un `.s` normal: `-Wl,-presetVec=0h,-pintentry=4h`.
3. **El resto**, según su clase y **el mayor primero** (a igual tamaño, el primero del fuente):
   - `CODE`: en la primera página de 0x800 palabras con sitio, en el hueco libre más alto donde quepa; al final del hueco si es el único de la página o no llega al final de ella, y al principio si no. Con `-p` en 0 los demás van al final de la memoria; con `-p` en otra dirección suelen ir detrás.
   - `BANK0`…`BANK3` y `COMMON`: desde la dirección más baja. La clase genérica `RAM`, después de ellas.
   - Un psect sin clase y sin `-p` es un error, como en el enlazador.
4. `ORG` dentro de un psect relocalizable es un **desplazamiento** desde su comienzo y no puede retroceder.
5. Flags: `abs`, `ovrld`, `class=`, `delta=`, `space=`, `reloc=`, y se aceptan `size`, `limit`, `with`, `optim`, `merge`, `split`, `global`, `local`, `pure`, `noexec`, `note`. `bit` aún no.

`#include <xc.inc>` define los psects `code` (`CODE`), `data` (`STRCODE`), `udata` (`RAM`), `udata_bank0`…`udata_bank3` (`BANKn`) y `udata_shr` (`COMMON`);
sin el `#include`, `PSECT code` no tiene clase.

### `xc.inc` y los registros

Con `#include <xc.inc>` (o `INCLUDE <xc.inc>`) el Device Pack da: cada **registro** con su **dirección completa** (`TRISB` = `0x86`),
cada campo con `REGISTRO_CAMPO_POSN`/`_POSITION` (número de bit), `_SIZE`/`_LENGTH` y `_MASK`, y los **campos como macros** que valen `REGISTRO,bit`
(`RB5` → `PORTB,5`, así `btfss RB5`). Igual que en pic-as, un campo de una sola letra (`C`, `Z`) o repetido en varios registros no tiene macro:
se usa `STATUS_Z_POSN`.

Los demás nombres del `<xc.inc>` de Microchip (`CARRY`, `GO_nDONE`, `ADCON0_CHS_MASK`, `EEDATA`…) salen de `devices/<pic>/xc_inc.json`, generado desde el Device Family Pack con `devices/xc_inc_from_dfp.py` (Apache 2.0, [devices/NOTICE-xc_inc.md](../devices/NOTICE-xc_inc.md)). Como en PIC-AS, las macros de bit incluyen `BANKMASK`. Una prueba ensambla **todos** los nombres de los tres dispositivos y compara la imagen con PIC-AS. No están en `@asm_function`, que usa solo los de `registers.json`.

### `CONFIG`

`CONFIG FOSC = INTRC_NOCLKOUT, WDTE = OFF` o entre comillas `CONFIG "WDTE = OFF"`. Reglas, comparadas con PIC-AS
(XC8 4.00, DFP PIC16Fxxx 1.9.176) en los tres dispositivos (`crates/pyxpic-pic14/tests/asm_config_picas.rs`):

| Caso | Resultado |
|---|---|
| Un **nombre** (`ON`, `XT`, `INTOSCIO`) | El valor lógico del campo, repartido en sus bits aunque no sean contiguos |
| Un **número** | Son los bits crudos desde el primer bit del campo: en el `FOSC` del PIC16F628A (bits 4 y 1:0), `FOSC = 0x10` enciende el bit 4. Lo que sobra se descarta con `ASMW001` |
| Una palabra entera (`CONFIG CONFIG1 = 0x20D4`) | Solo cambian los bits implementados (los de sus campos); los demás conservan el valor por defecto, con `ASMW001` si el número pedía otra cosa |
| Repetir | El mismo valor vale; dar **otro** valor a un bit ya fijado (también entre una palabra entera y un campo) es un error |
| Palabras no mencionadas | Si se declara alguna, salen con su valor por defecto (`0x3FFF`); `IDLOC` por sí solo no las emite |

Los nombres están en `devices/<pic>/config.json`: `names` y, cuando PIC-AS usa otro, `aliases` (en el PIC16F628A: `ECIO`, `INTOSCIO`, `INTOSCCLK`,
`EXTRCIO`, `EXTRCCLK`, `DATA_CP_ON`, `DATA_CP_OFF`).

**Diferencia que queda:** `pyxpic asm` también acepta en el PIC16F628A los nombres de `FOSC` propios de PyxPic (`EC`, `INTRC_NOCLKOUT`,
`INTRC_CLKOUT`, `EXTRC_NOCLKOUT`, `EXTRC_CLKOUT`), que usan `--config` y `pyxpic.toml`; **PIC-AS los rechaza**. Un `.s` que deba servir en XC8 usa
los nombres de la lista anterior.

> Los nombres de valor de los tres dispositivos se contrastaron con PIC-AS (arriba). Los de un solo bit `ON`/`OFF` siguen el significado ("`CP = ON` = protección de código activa").

## Diferencias con PIC-AS

Medido contra PIC-AS (XC8 4.00, DFP PIC16Fxxx 1.9.176). La imagen coincide en instrucciones, números, expresiones, directivas, macros,
`BANKSEL`/`PAGESEL`/`fcall`, tablas y psects colocados con `-p` o `abs`; la comparación se repite con
`cargo test -p pyxpic-pic14 --test asm_picas` (necesita XC8). Lo que sigue es distinto.

**Colocación con `-p` en direcciones poco habituales.** La regla de los psects sin `-p` se contrastó con PIC-AS en casos aleatorios: coincidió en todos los de código sin `-p` o con `-p` en 0 (600) y en los de RAM (597), y en 290 de 300 con `-p` en direcciones arbitrarias de la memoria de programa. Las clases `STRCODE`, `STRING`, `CONST` y `ENTRY` conservan el primer hueco desde abajo y **no** se han comparado sin `-p`.

**`pyxpic asm` es más estricto (a propósito).** PIC-AS trunca en silencio y aquí es un error:

| Fuente | PIC-AS |
|---|---|
| `movlw 256`, `movlw -129` | se queda con los 8 bits bajos |
| `goto 0x800`, `call -1` | se queda con 11 bits y salta a otra parte |
| `movwf 0x80` (registro de otro banco sin `BANKMASK`) | escribe en `0x00` |
| `DW 0x4000`, `DB 256` | lo guarda tal cual |
| argumentos de más en una macro | los ignora |

Con `-Wl,--fixupoverflow=ignore` los operandos se truncan también aquí.

**`pyxpic asm` es más permisivo.** PIC-AS 4.00 rechaza: `ELSIF`, `10d`, código después de `END`, errores de sintaxis dentro de una rama `IF`
falsa, y da `phase error` con `ALIGN` en los casos probados. Tampoco admite solapar con una palabra entera un ajuste de `CONFIG` dado como número, aunque los bits coincidan.

**`fcall`/`ljmp` en un psect `abs`.** PIC-AS vuelve a seleccionar siempre la página 0; `pyxpic asm`, la página donde está la instrucción, que es
lo que PIC-AS hace en un psect reubicable.

**`disasm --pic-as`.** Ensamblada con PIC-AS, su salida reproduce las 16 384 palabras de programa, huecos, `IDLOC` y EEPROM. Se pierde en dos
casos: si el `.hex` solo traía una palabra de configuración del 16F887 se emiten las dos, y los bits no implementados que estuvieran a 0 salen en 1.

## Las 35 instrucciones

| Forma | Instrucciones |
|---|---|
| `OP f[,w\|f]` | `ADDWF` `ANDWF` `COMF` `DECF` `DECFSZ` `INCF` `INCFSZ` `IORWF` `MOVF` `RLF` `RRF` `SUBWF` `SWAPF` `XORWF` |
| `OP f` | `CLRF` `MOVWF` |
| `OP f,bit` | `BCF` `BSF` `BTFSC` `BTFSS` |
| `OP k` (0..=255) | `ADDLW` `ANDLW` `IORLW` `MOVLW` `RETLW` `SUBLW` `XORLW` |
| `OP dirección` | `CALL` `GOTO` |
| sin operandos | `CLRW` `CLRWDT` `NOP` `RETFIE` `RETURN` `SLEEP` |

`MOVFW`, `SETC`, `BZ`… (pseudoinstrucciones de MPASM que pic-as no implementa) y `MOVLB`, `BRA`… (de otra familia, PIC16F1xxx) dan un error que explica qué escribir.

## Errores

Formato `archivo:línea:col: error[ASMnnn]: mensaje`; se informan **todos**, en orden. Los de MPASM llevan la forma de PIC-AS equivalente
(`__CONFIG` → `CONFIG`, `CBLOCK` → `PSECT` + `DS`, `loop` sin `:` → `loop:`).

| Código | Regla |
|---|---|
| `ASM001` | Carácter o número inválido |
| `ASM002` | Instrucción o directiva desconocida, de otra familia, de MPASM o etiqueta sin `:` |
| `ASM003` | Cantidad o forma de operandos incorrecta |
| `ASM004` | Valor fuera de rango o desbordamiento del operando (falta `BANKMASK`/`PAGEMASK`) |
| `ASM005` | Símbolo no definido, repetido o reservado |
| `ASM006` | Dirección ocupada o fuera de rango, `ORG` hacia atrás, psects que se solapan o no caben |
| `ASM007` | Regla de una función `@asm_function` (ver [asm-inline.md](asm-inline.md)) |
| `ASM008` | Directiva o forma de pic-as todavía no soportada |
| `ASM009` | Código o datos fuera de un `PSECT` |
| `ASM010` | Flag, clase o delta de `PSECT` inválidos, o instrucción en un psect de datos |
| `ASM011` | `PROCESSOR` no coincide con el dispositivo |
| `ASM012` | `ERROR` del usuario |
| `ASM013` | `CONFIG`: ajuste o valor inexistente, repetido o sin dispositivo |

Dos sentencias en la misma dirección son siempre un error, aunque escriban el mismo valor.

## Diferencias deliberadas con pic-as

- Un solo archivo y un solo módulo: `EXTRN` y varios `.s` no están soportados (enlazar módulos sería otro proyecto).
- Sin el optimizador del ensamblador (pic-as tampoco optimiza: `ASMOPT` se ignora).
- El orden de los dos `BCF`/`BSF` de `BANKSEL` es RP1 y después RP0, comprobado byte a byte con `pic-as` 4.00 (también el número de palabras de cada directiva según el PIC; ver la tabla de arriba)
  (el `fcall` sí reproduce el ejemplo de la guía).

## Convertir un programa de MPASM (`--from-mpasm`)

```
pyxpic asm --from-mpasm programa.asm [-o programa.s] [-mcpu=16F887]
```

Reescribe un programa **absoluto** de MPASM (`org`, `cblock`, `__CONFIG`) a PIC-AS; no ensambla. El dispositivo sale de `LIST p=`, `PROCESSOR` o
`#include <p16f887.inc>` (o de `-mcpu`). Ejemplo: `examples/asm/mpasm/blink_rd0.asm`.

Qué traduce: números sin prefijo (hexadecimales en MPASM, salvo `radix dec`/`list r=dec`), `h'FF'`, `d'10'`, `b'..'`, `.10`; `#include <pXXX.inc>` → `<xc.inc>`;
`__CONFIG _CONFIG1, _WDT_OFF & …` → `CONFIG CONFIG1 = 0x….` (la palabra se calcula como MPASM: lo no nombrado queda en 1; los nombres salen de
`devices/<pic>/mpasm.json`, generado por `devices/mpasm_from_dfp.py` desde el EDC del DFP); `cblock` → `EQU` con las mismas direcciones; `STATUS,RP0` →
`STATUS,STATUS_RP0_POSN`; registros de bancos altos → `BANKMASK()`; `movfw`, `clrc`, `setc`, `skpz`, `bz`, `negf`… → instrucciones reales.

Lo que no convierte (programas relocatables con `udata`/`code`/`res`, `lcall`, `de`, `__idlocs`, directivas desconocidas) queda como comentario
`; MPASM sin convertir:`, se avisa por línea y el código de salida es 1. **Límite**: la equivalencia con la salida de MPASM real no se ha comprobado
(MPASM no está instalado); se prueba contra un PIC-AS escrito a mano con la misma imagen HEX.

## Exportar el ensamblador de un programa (`build --emit asm`)

```
pyxpic build programa.py --emit asm [-o salida.hex]     # escribe salida.hex y salida.s
```

El `.s` es el programa compilado en sintaxis PIC-AS: `PROCESSOR`, `#include <xc.inc>`, `CONFIG` con los nombres del Device Pack, los datos globales como `EQU`,
etiquetas (el nombre de cada función y `L_xxxx` en los saltos), registros y bits por nombre (`PORTD`, `BANKMASK(TRISD)`, `STATUS_RP0_POSN`) y, antes de cada
grupo de instrucciones, la línea del programa que lo produjo. Sirve para ver qué decidió el compilador y como puente al ensamblador real.

Antes de escribirlo, `pyxpic` lo ensambla y comprueba que da **la misma imagen**; si no, falla con el código 70 y no entrega un `.s` que mienta. Las pruebas lo
repiten con los 46 ejemplos de `examples/python` y, con `PYXPIC_TEST_PIC_AS` y `PYXPIC_TEST_XC8_DFP`, con PIC-AS 4.00 real (probado con `blink.py`).

Límites: los temporales y locales (RAM compartida) salen con la dirección numérica, sin nombre; los `CALL`/`GOTO` de más allá de la página 0 (0x800) llevan la
dirección numérica en vez de etiqueta; el código de alto nivel no garantiza una secuencia ni ciclos fijos, lo que manda es el listado.
