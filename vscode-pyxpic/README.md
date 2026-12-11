# PyxPic IDE para VS Code

**Versión de la extensión: 0.1.63.** VS Code muestra este número en el resumen y desde el manifiesto de la extensión en la vista Extensiones.

Extensión para VS Code de escritorio. Usa el compilador PyxPic instalado en el host; no necesita GPASM ni XC8 para crear, comprobar y compilar proyectos.

1. Compila la CLI con `cargo build -p pyxpic-cli` desde la raíz del repositorio.
2. Abre `vscode-pyxpic` en VS Code y pulsa F5 para iniciar una ventana de desarrollo de extensiones. Abre allí el repositorio o tu proyecto PyxPic en un espacio de trabajo de confianza.
3. Al abrir un ejemplo dentro del repositorio, la extensión busca la CLI compilada y sus Device Packs automáticamente. También puedes usar **Seleccionar compilador** y **Seleccionar Device Packs** en la barra lateral. Se guardan por carpeta del proyecto cuando el archivo activo pertenece a una carpeta abierta; si no, en los ajustes del usuario. Cancelar no modifica la configuración.
4. Selecciona el icono PyxPic de la barra de actividad y abre **Inicio de PyxPic**. Desde allí puedes crear un proyecto, abrir un ejemplo y ver si el compilador y los Device Packs están listos.
   La sección **Pinout** permanece visible en la misma barra lateral y sigue el PIC declarado en el archivo o el perfil de proyecto activo.
5. **Crear proyecto** es un asistente: nombre, carpeta, lenguaje (Python o BASIC), PIC y reloj (los PIC y sus relojes salen de `pyxpic devices`, así que un Device Pack nuevo aparece solo). **Configurar PIC…** es un asistente de tres pasos (PIC, reloj y ajustes como watchdog, MCLR, LVP o protección) que evita editar `pyxpic.toml` a mano: pide confirmación, actualiza el programa y el perfil (deja copias `.bak`) y, si algo no es válido, no cambia nada. En un programa sin proyecto crea su `pyxpic.toml`. Ejecuta `pyxpic init`: crea `pyxpic.toml` (dispositivo, reloj y salida) y un `main.py` válido, sin sobrescribir carpetas existentes; al finalizar puedes abrir la nueva carpeta como proyecto de VS Code.
6. Abre un archivo `.py` y usa **Verificar código** o **Compilar a HEX**. Compilar deja el `.hex` y, a su lado, un `.S` en sintaxis PIC-AS: es el desensamblado de ese `.hex` (direcciones y registros numéricos, sin los nombres del programa) y al ensamblarlo (con PIC-AS o con `pyxpic asm`) sale el mismo `.hex`. Un `.S` escrito a mano no se sobrescribe y **Limpiar** solo borra los generados. Ambos botones aparecen juntos en el editor; los mensajes se muestran en Salida → PyxPic y los diagnósticos en Problemas.
7. **PyxPic: Abrir ejemplo** busca archivos Python bajo carpetas `examples` del espacio de trabajo abierto.

## Code Configurator (tipo MCC) y asistente de proyecto

`PyxPic: Abrir Code Configurator` configura el reloj, los fusibles, las patas y los periféricos de forma visual (como el
MPLAB Code Configurator, también para los PIC clásicos que MCC no reconoce) y genera `drivers/` con la API
de MCC Classic en C o una rutina de inicio en ensamblador al elegir **XC8 / PIC-AS**. El destino **PyxPic** genera BASIC
o Python para los PIC compatibles. Si eliges un lenguaje diferente al del proyecto abierto, el ejemplo se genera en
`mcc_examples/<lenguaje>/` con su propio `pyxpic.toml`. `PyxPic: Nuevo proyecto (asistente tipo MPLAB)`
crea un proyecto (PIC, destino, lenguaje y reloj), importa uno de MPLAB X o parte de un `.hex`. Los PIC salen de los
Device Family Packs de Microchip (`~/.mchp_packs/*.atpack`). Detalle en `docs/code-configurator.md`.

## Grabar con un K150

La barra de estado tiene siempre **Verificar**, **Compilar**, **Grabar**, **COM** (puerto del K150), **Serial** y **Limpiar** (vacía todo el contenido de la carpeta `build`). Atajos: `Ctrl+Alt+P` y después `V`, `B`, `F`, `K`, `S` o `C`, en ese orden.

La sección **Grabador K150** de la barra lateral y el botón ⚡ **Compilar y grabar** (editor, panel y barra de estado) graban el PIC. Necesitan la extensión [PicBrnCraft](https://github.com/yetto-tools/PicBrnCraft/releases/latest) 0.4.0 o posterior, que trae el programador; PyxPic no habla con la placa.

| Acción | Qué hace |
|---|---|
| **Compilar y grabar** | Compila y, solo si termina bien, graba ese `.hex` en el PIC del programa. |
| **Grabar el último HEX** | Graba sin compilar; avisa si el código cambió desde entonces. |
| **Verificar / Leer / Borrar / En blanco / Leer ID / Fusibles** | Sobre el chip que declara el programa (en un proyecto, el del perfil). |
| **Elegir puerto o simulador** | Puerto COM, o el simulador para probar sin placa. |
| **Prueba de voltajes** | Enciende VCC y VPP **sin chip** en el zócalo. |

Grabar y borrar piden confirmación. Sin PIC declarado no se hace ninguna operación sobre el chip.

## Instalar el `.vsix` y probar la extensión

```
cd vscode-pyxpic
npx @vscode/vsce package                      # genera pyxpic-ide-x.y.z.vsix
code --install-extension pyxpic-ide-x.y.z.vsix   # desde una terminal; con doble clic se abre el instalador de Visual Studio
```

Pruebas (necesitan `cargo build -p pyxpic-cli`):

- `npm test`: la lógica, con un VS Code simulado y la CLI real. Las de XC8 se omiten si no está instalado.
- `npm run test:vscode`: dentro de un **VS Code real** con perfil y carpeta temporales (rutas con espacios, diagnósticos, compilar, cancelar, CLI ausente, Device Packs externos, BASIC, pinout, recursos y asistentes). No corre en el CI y no comprueba el aspecto visual ni la accesibilidad.

## C y ensamblador con XC8 / PIC-AS

**Compilar** y **Grabar** usan la entrada del proyecto, aunque esté abierto otro archivo. Para cambiarla, usa
**PyxPic: Establecer archivo principal…** en la paleta o en el menú contextual de un archivo de código en el Explorador.
La extensión guarda la ruta en `[project].main` de `pyxpic.toml`. Si el manifiesto omite la entrada, busca un archivo `main`
con extensión C, Python, BASIC o ASM en la raíz del proyecto.

Con **XC8** instalado (y el Device Family Pack del chip), la extensión compila `.c` con `xc8-cc` y `.S`, `.s` o `.asm` con `pic-as`: botón **Compilar** (o **Compilar y grabar**) con el archivo abierto.

- Salida en `build/` junto al fuente: `nombre.hex` y, en C, `nombre.S` con el ensamblador de XC8. Intermedios en `build/xc8/`.
- El PIC sale de `PROCESSOR 16F887` (ensamblador) o de un comentario `// PIC: 16F887` (C); si no está, se pregunta una vez.
- Si el fuente usa `PSECT resetVec` o `intEntry`, se añaden sus opciones `-Wl` (0h y 4h). Otras opciones: `pyxpic.xc8Options`.
- En un `pyxpic.toml`, compila `main` y los archivos de `sources` del mismo lenguaje como una unidad; C se enlaza con XC8 y ASM se ensambla/enlaza con PIC-AS. Los proyectos `.X` de MPLAB X no se importan automáticamente y la sintaxis MPASM antiguo no la admite PIC-AS.

## Registros (`pyxpic.regs`)

El autocompletado ofrece los registros del PIC del programa en `from pyxpic.regs import …`, sus métodos y bits tras `REGISTRO.` y las operaciones tras `REGISTRO.BIT.`. Salen del Device Pack, así que un 16F628A no ofrece `PORTD` ni `ANSEL`.

## Archivo suelto o proyecto

La extensión distingue dos formas de trabajar; la barra de estado dice cuál está activa (`PyxPic · archivo suelto` o `PyxPic · proyecto nombre · perfil`) y al pulsarla se puede cambiar.

| | **Archivo suelto** (**Abrir archivo…**) | **Proyecto** (**Abrir proyecto…**) |
|---|---|---|
| Qué es | Un `.py` por sí solo, como siempre. | Una carpeta con un `pyxpic.toml` (se busca desde el archivo hacia arriba). |
| Compilar | **Pregunta dónde guardar** el `.hex`. | **No pregunta nada**: usa el perfil de destino (dispositivo, reloj, configuración) y su salida, por ejemplo `build/nombre.hex`. |
| Comprobar | Con el dispositivo que declare el archivo. | Con el dispositivo y el reloj del perfil. |
| Perfil | No hay. | **Perfil de destino** elige uno (se recuerda por proyecto); **Revisar proyecto** ejecuta `pyxpic project check`. |

**Abrir archivo…** abre un `.py` como archivo suelto aunque esté dentro de un proyecto (en la barra de estado también hay **Tratar este archivo como archivo suelto** y **Usar el proyecto de este archivo**). **Abrir proyecto…** pide la carpeta con `pyxpic.toml`: si no la tiene, ofrece crear el proyecto ahí.

**Al compilar o comprobar, el panel Salida se abre y se selecciona solo** (canal PyxPic), sin quitar el foco del editor, y muestra el proyecto, el perfil, el dispositivo, el reloj y la ruta del `.hex`; el aviso final dice dónde quedó el archivo.

La sección persistente **Recursos** compara el uso medido durante la última compilación con la ROM y RAM disponibles del Device Pack. También muestra RAM total, EEPROM y los periféricos referenciados por los imports del archivo frente al catálogo del PIC.

Los archivos Python con imports `from pyxpic... import ...` se abren en el modo PyxPic: se mantiene el resaltado de Python y se evita aplicarles los diagnósticos de Pylance para Python convencional. **Comprobar archivo** y **Compilar** muestran en Problemas los errores y avisos del compilador; al editar se eliminan y al guardar se comprueba el archivo de nuevo. La opción `pyxpic.checkOnSave` desactiva esa comprobación. Si la CLI no está configurada, no hay diagnóstico semántico automático: consulta Salida → PyxPic. El texto emergente ofrece una ayuda inicial para tipos y funciones comunes, y el autocompletado propone tipos y métodos de ADC y UART; todavía no cubren toda la API. Para volver manualmente a Python, usa el selector de lenguaje de VS Code.

Si tienes **Code Spell Checker** (`streetsidesoftware.code-spell-checker`), la extensión le registra para el modo PyxPic los diccionarios de Python y las palabras de la API (`cspell/pyxpic-words.txt`), para que `elif`, `pyxpic` o `UART` no salgan como palabras desconocidas. Es opcional: sin él no cambia nada. Los comentarios en español necesitan además su diccionario de español.

El autocompletado y la ayuda también incluyen `CLOCK`, `Internal`, `Crystal`, `Hz`, `kHz` y `MHz`. La configuración real del reloj se describe en [la guía del SDK](../docs/sdk-reloj.md).

El pinout se elige automáticamente desde el código fuente y, si no hay declaración, desde el perfil activo de `pyxpic.toml`. El selector permanece disponible para inspeccionar cualquier Device Pack instalado y permite volver a **Automático**; esa elección solo cambia la vista y no modifica el proyecto. Esta versión no implementa comprobación continua mientras se escribe, informe de memoria, terminal serie, simulación visual ni depuración. El comando de compilación puede sustituir el HEX seleccionado; el diálogo de guardado es el del editor.

**Seleccionar PIC-AS (opcional)** guarda su ruta para que la extensión encuentre XC8/PIC-AS. Al compilar C o ensamblador con XC8 instalado se pregunta qué compilador usar (`pyxpic.cAsmCompiler` permite fijarlo). `pyxpic.dfpPath` admite un `.atpack`, que se extrae solo, o una carpeta. Con `xc8`, C usa `xc8-cc` y ASM usa `pic-as`; con `"pyxpic"` se usa el compilador local de PyxPic. PyxPic no necesita XC8 para compilar.

Para verificar las pruebas: `npm test` dentro de `vscode-pyxpic` (o `node --test vscode-pyxpic/test/commands.test.js vscode-pyxpic/test/projectmode.test.js` desde la raíz; pasar la carpeta entera falla en Node 24). Necesitan la CLI compilada (`cargo build -p pyxpic-cli`).

## PyxPic BASIC (`.bas`)

Los archivos `.bas` son PyxPic BASIC (estilo PICAXE, `docs/basic-picaxe.md`): resaltado, ayuda al pasar el cursor, completado de comandos y de métodos del SDK, comprobación al guardar con `PYB....` y `PYP....` en Problemas, y los botones Verificar, Compilar y Limpiar. El PIC se detecta de `DEVICE PIC16F887`. Si otra extensión ya reclama `.bas` (por ejemplo una de Visual Basic o de VBA), asócialo con `"files.associations": { "*.bas": "pyxpic-basic" }`.

## Recursos del programa

La sección **Recursos** muestra lo que el compilador mide con `pyxpic memory --format json` para el archivo activo (con el mismo dispositivo y perfil que **Compilar**): palabras de programa usadas y libres, RAM del compilador, pila de hardware, RAM por banco, periféricos y pines. Se mide sola al verificar o compilar sin errores y con el botón de actualizar (**PyxPic: Medir recursos del programa**). Si el archivo cambia después de medir, lo marca como **desactualizado**; si la medición falla (la CLI no está, un error de compilación), dice por qué y conserva la última medición correcta; si el resultado es **parcial** (funciones en ensamblador), lo dice con sus notas. Nada se graba en el PIC.

## Terminal serial

La sección **Terminal serial** usa `pyxpic monitor`: elige puerto y velocidad, muestra lo recibido en ASCII o hexadecimal con marcas de tiempo y filtro, envía texto (o bytes en hexadecimal) y copia el registro. **Simular archivo** muestra la salida por UART del archivo activo en el simulador, sin hardware. El puerto lo abre la CLI: detén la sesión antes de grabar el PIC. Detalles en `docs/monitor-serial.md`.
