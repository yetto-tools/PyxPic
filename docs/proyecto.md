# El archivo de proyecto: `pyxpic.toml`

**Estado: implementado (primera entrega de #37).** Un archivo opcional que da al compilador el programa principal, la carpeta de Device Packs y uno o más **perfiles de destino**: dispositivo, reloj, palabras de configuración y salida, sin editar el fuente. Sin `pyxpic.toml` todo sigue funcionando como antes.

```toml
[project]
name = "parpadeo"                  # opcional
main = "main.py"                   # programa por defecto: `pyxpic build` sin archivo
sources = ["lib.c", "util/*.c"]   # C: se compilan y enlazan con `main`; ASM admite `lib.s`/`asm/*.s`
devices_dir = "../../devices"      # carpeta de Device Packs (relativa a este archivo)
default_target = "interna"         # perfil por defecto (o el único, si solo hay uno)

[target.interna]                   # un perfil por destino
device = "PIC16F887"
clock = "Internal 4MHz"        # la misma declaración que en el fuente (docs/sdk-reloj.md)
output = "build/parpadeo_interna.hex"

[target.cristal]
device = "PIC16F887"
clock = "Crystal 20MHz"
config = { WDTE = "OFF" }          # palabras de configuración por nombre, como --config
output = "build/parpadeo_cristal.hex"
```

```
pyxpic build                       # perfil por defecto
pyxpic build --target cristal      # el mismo programa para otro destino
pyxpic build --project otro/pyxpic.toml
pyxpic check | pyxpic ir            # también leen el proyecto
```

## Limpiar la salida: `pyxpic clean`

`pyxpic build` escribe un solo archivo, el `.hex` (en `-o`, en la `output` del perfil o junto al programa con la extensión `.hex`). `pyxpic clean` calcula **la misma ruta** y borra ese archivo, nada más:

```
pyxpic clean                       # todos los perfiles del proyecto
pyxpic clean --target cristal      # solo la salida de ese perfil
pyxpic clean programa.py           # programa suelto: programa.hex
pyxpic clean -o build/fw.hex       # una ruta concreta (como -o en build)
pyxpic clean --dry-run             # lista lo que borraría, sin borrar
```

No recorre carpetas ni borra por patrón: un `.hex` que `build` no escribiría no se toca. Se niega (código 2, sin borrar nada) a tocar un `.py`, un `.toml`, un `.s`, el `pyxpic.toml` o un directorio, aunque una `output` mal escrita apunte ahí. Una carpeta de salida (`build/`) que queda vacía se quita; la carpeta del proyecto y la actual, nunca. Un archivo que ya no existe se avisa y no es un error. Lo que `clean` no sabe es lo que `build` escribió con una ruta distinta de la actual (por ejemplo, antes de cambiar la `output` de un perfil).

Se busca el `pyxpic.toml` **más cercano** al programa (en su carpeta o en las de arriba) o a la carpeta actual si no se da programa. Las rutas del archivo son relativas **a él**. Un ejemplo completo está en `examples/python/proyecto/`.

## Crear y revisar: `pyxpic init` y `pyxpic project check`

```
pyxpic init [carpeta] [--name NOMBRE] [--device PIC16F887] [--clock "Crystal 20MHz"] [--language python|basic|c|asm] [--devices-dir DIR]
pyxpic project check [--project pyxpic.toml] [--target perfil] [--format text|json] [--devices-dir DIR]
```

**`pyxpic init`** crea `pyxpic.toml` y un programa de partida en la carpeta (por defecto la actual). `--language` admite `python`, `basic`, `c` y `asm`: genera `main.py`, `main.bas`, `main.c` o `main.s`. C usa el encabezado XC8 compatible y `_XTAL_FREQ` derivado del reloj del perfil; ASM usa sintaxis PIC-AS. En un proyecto ASM, `main` y `sources` `.s`/`.asm` se ensamblan juntos. No se mezclan fuentes C y ASM en el mismo proyecto porque todavía no existe un ABI de objetos común. El dispositivo por defecto es `PIC16F887` (acepta `16f887` y `PIC16F887`) y el reloj, el que el dispositivo tiene tras el reset (`Internal 4MHz`); con `--devices-dir` el proyecto recuerda dónde están los Device Packs (`devices_dir`). **Antes de escribir nada** comprueba que el dispositivo y el reloj son válidos. **Nunca sobrescribe**: si ya existe `pyxpic.toml` o el archivo principal, termina con error y no toca los existentes.

**`pyxpic project check`** revisa el proyecto **sin modificar ningún archivo** (ni siquiera crea la carpeta de salida). Para cada perfil (o solo `--target`) comprueba: el dispositivo y su Device Pack (y que no contradiga al del programa), el reloj con las reglas de `docs/sdk-reloj.md`, cada palabra de configuración por nombre y valor, que el programa exista y su análisis completo para ese destino (errores y avisos con archivo, línea y código). Sale con **0** si todos los perfiles están bien, **1** si alguno tiene errores y **2** si no encuentra o no puede leer el proyecto.

El formato `--format json` es **versionado** (`"version": 1`) para herramientas como la extensión de VS Code:

```json
{ "version": 1, "file": "...pyxpic.toml", "name": "p", "main": "...main.py", "devices_dir": "...", "default_target": null,
  "ok": false,
  "targets": [
    { "name": "ok", "status": "ok", "device": "PIC16F887", "config": { "WDTE": "ON" }, "output": null,
      "clock": { "declaration": "Crystal 8MHz", "description": "Crystal 8 MHz (FOSC = HS)" },
      "errors": [], "warnings": [] },
    { "name": "mal", "status": "error", "device": "PIC16F887", "clock": { "declaration": "Crystal 24MHz", "description": null },
      "config": {}, "output": null, "errors": ["[target.mal] clock = \"Crystal 24MHz\": ... PYP2194 ..."], "warnings": [] } ] }
```

Los Device Packs se buscan en `devices_dir` del proyecto, en `$PYXPIC_DEVICES` y en `./devices`: un proyecto creado **fuera** de la carpeta del compilador necesita `--devices-dir` (o la variable de entorno) para encontrarlos.

## Reconfigurar: `pyxpic project set`

```
pyxpic project set [--target perfil] [--create] [--dry-run] [--unset CLAVE]... [CLAVE=VALOR]...

pyxpic project set clock="Crystal 20MHz" config.WDTE=ON       # el perfil por defecto (o el único)
pyxpic project set --target cristal device=PIC16F887               # un perfil concreto
pyxpic project set --target nueva --create device=PIC16F887 clock="Internal 8MHz"
pyxpic project set --unset config.WDTE --unset output
pyxpic project set project.default_target=cristal project.name=termometro
pyxpic project set --dry-run clock="Crystal 8MHz"              # solo muestra los cambios
```

Claves de perfil: `device`, `clock`, `output` y `config.AJUSTE` (un entero queda como entero: `config.BOREN=1`). Claves de proyecto (no necesitan perfil): `project.name`, `project.main`, `project.devices_dir`, `project.default_target`. `--create` crea el perfil si no existe y `--unset` quita una clave (al quitar la última `config.*` desaparece la tabla `config`).

- **Edita, no reescribe:** el archivo se modifica con `toml_edit`: los **comentarios** (de línea y de final de línea), el orden y los espacios **se conservan**; solo cambia lo pedido.
- **Valida el resultado entero antes de escribir:** estructura del archivo y el perfil cambiado con las mismas reglas de `project check` (dispositivo y pack, **el programa no declara otro dispositivo**, reloj, configuración, análisis del programa). Si algo queda inválido, **no se escribe nada**, ni la copia, y sale con código 1 explicando qué.
- **Copia de seguridad:** antes de escribir guarda la versión anterior en `pyxpic.toml.bak` (se reemplaza en cada cambio). Un cambio que no cambia nada (`clock` al mismo valor) no escribe ni crea copia.
- **`--dry-run`** muestra los cambios (`placa.clock: Internal 4MHz -> Crystal 20MHz`) y los avisos, y no escribe nada.
- Códigos de salida: 0 bien, 1 el cambio dejaría el archivo o el perfil inválido, 2 uso incorrecto (clave desconocida, falta `CLAVE=VALOR`, varios perfiles sin `--target`, perfil inexistente sin `--create`) o error de lectura/escritura.

## Quién manda

1. **La línea de comandos** manda sobre el perfil: `--config WDTE=OFF` gana al `config = { WDTE = "ON" }` del perfil (sin "se indica dos veces"), y `-o` gana a `output`.
2. **El fuente manda sobre el perfil** en lo que declara:
   - **Dispositivo:** si el programa tiene `from pyxpic.device import PIC16F887` y el perfil pide **otro**, es un **error** con los dos nombres y el archivo (`el programa declara 'from pyxpic.device import PIC16F887' y el perfil 'otra' de pyxpic.toml pide PIC16F886`). Si pide el mismo, no pasa nada.
   - **Reloj:** si el programa declara `CLOCK: ...` o `CLOCK_HZ`, el perfil **no lo cambia**; si el del perfil es distinto, se **avisa** (`manda el programa`).
3. **El perfil completa lo que el fuente no dice:** un programa **sin** `from pyxpic.device import ...` todavía toma el dispositivo del perfil, pero **lo avisa** (`PYP3018`): el código debe decir para qué PIC está escrito, y el perfil lo comprueba (punto 2). Sin reloj toma el del perfil. El dispositivo sigue siendo obligatorio en `pyxpic build`: si no está en ningún lado, el error dice dónde ponerlo (el reloj, si falta, toma el por defecto del dispositivo con un aviso, como siempre).
4. `CLOCK` fija el oscilador (`FOSC`), así que un `config = { FOSC = ... }` en el perfil con un reloj declarado es el mismo error que con `--config FOSC` (docs/sdk-reloj.md).

## Validación

El archivo se valida **entero** antes de compilar, con el nombre del archivo y las claves válidas en el mensaje:

| Error | Ejemplo del mensaje |
|---|---|
| Sección desconocida | `la seccion 'proyecto' no existe (admite: project, target)` |
| Clave desconocida | `[target.a] la clave 'devce' no existe (admite: device, clock, config, output)` |
| Tipo equivocado | `[target.a] 'device' es un texto no vacio`, `'config' es una tabla` |
| `default_target` inexistente | `no hay [target.x] (hay: a, b)` |
| Varios perfiles sin elegir | `hay varios perfiles (a, b) y ninguno por defecto: elige uno con --target o fija default_target` |
| Perfil inexistente | `no hay un perfil 'zzz'; hay: a, b` |
| `--target` sin proyecto | `--target necesita un pyxpic.toml` |
| Reloj inválido en el perfil | Las mismas reglas del fuente: `[target.a] clock = "Internal 20MHz" no es valido` con el `PYP2194` |

Los errores de lectura salen con código de salida 2; los de contenido (dispositivo contrario, reloj inválido) con 1. La carpeta de `output` se **crea** si falta.

## Lo que no está (todavía)

- **`pyxpic project migrate --dry-run`** (comparar el programa contra otro MCU, con propuesta de remapeo de pines) y las pantallas del asistente de la extensión (ver `docs/spec/04_IDE_WIZARD.md`): `init`, `project check` y `project set` ya son la base sobre la que se apoyarán. **Pedir confirmación interactiva** antes de escribir tampoco está: el equivalente es `--dry-run` más la copia `.bak`.
- **`targets/*.toml` separados, lockfile, varios programas por proyecto, perfiles `Debug`/`Release`** y una opción global por usuario.
- **`pyxpic migrate --dry-run`** para comparar el programa contra otro MCU.
- **Compilar contra todos los perfiles** de una vez (`--target all`).
- **Programador y puerto de grabación** (`pyxpic flash`): ver `docs/spec/07_HERRAMIENTAS.md`.

## Verificación

`crates/pyxpic-cli/tests/cli.rs` prueba también `project set` (solo cambian las claves pedidas y se conservan los comentarios, `--unset`, `--dry-run`, los cambios inválidos que no escriben nada, perfiles nuevos, claves de proyecto y los errores de uso), y `init` y `project check`: un proyecto recién creado que se revisa y compila sin editar nada, el alias del dispositivo y el reloj, que no se crea nada si algo no es válido ni se sobrescribe un archivo existente, todos los problemas por perfil (dispositivo contrario, reloj imposible, configuración inexistente o con valor inválido, programa ausente o con errores) sin modificar archivos, y el JSON versionado. `crates/pyxpic-cli/src/project.rs` (pruebas unitarias del análisis: un proyecto completo con rutas relativas, los errores con sus claves válidas y la elección de perfil) y `crates/pyxpic-cli/tests/cli.rs`: un proyecto que compila **sin argumentos** con dispositivo, reloj (`FOSC = HS`, 100 ms = 500 000 ciclos a 20 MHz), configuración (`WDTE`) y salida tomados del perfil y sin `from pyxpic.device import ...` en el fuente; el conflicto de dispositivo y el aviso de reloj; `--target`, `default_target` y `--config` sobre el perfil; los errores del archivo; y el ejemplo `examples/python/proyecto/` con sus dos destinos. **No probado en hardware.**

## Elegir y cambiar de PIC

```
pyxpic devices                                   # los PIC para los que se puede compilar (--format json para herramientas)
pyxpic init luz --device PIC16F628A              # proyecto nuevo para ese PIC
pyxpic project retarget PIC16F628A               # pasa el proyecto actual a otro PIC
pyxpic project retarget 16F887 --clock "Crystal 20MHz" --dry-run
```

`retarget` cambia la declaración del programa principal (`from pyxpic.device import ...` o `DEVICE ...`) y el perfil de destino; si el perfil
se llamaba como el PIC anterior, también lo renombra. **Compila en memoria antes de escribir**: si un pin no existe, un reloj no vale o el
backend del chip nuevo todavía no genera un periférico, muestra los errores y no cambia nada. No reasigna pines: eso lo decide quien programa.
Deja un `.bak` de cada archivo modificado. Los demás perfiles del proyecto no se tocan.

Criterios de aceptación (`crates/pyxpic-cli/tests/retarget.rs`): el proyecto cambiado compila; un cambio imposible no escribe ningún archivo;
`devices` solo ofrece relojes que el chip acepta.
