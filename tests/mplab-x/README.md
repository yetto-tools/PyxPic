# Pruebas independientes con MPLAB X Simulator

Estas pruebas se ejecutan en otra PC para contrastar el firmware generado por
PyxPic con el simulador de Microchip. La ejecución está pendiente: la presencia
de este directorio no significa que se haya probado ningún dispositivo.

## Primer caso: PIC16F873A, entrada digital en RA0/AN0

El programa `pic16f873a_gpio.py` configura RA0 como entrada y copia su estado
en la salida RB0. Este dispositivo también sirve para observar el arranque en
un PIC sin memoria común, pero el caso no prueba las interrupciones.

Requisitos: Windows, Rust/Cargo, MPLAB X IDE con Simulator y el pack
`Microchip.PIC16Fxxx_DFP` de Microchip en formato `.atpack`. Anota las versiones
exactas del IDE y del pack; comprueba en **Help > Release Notes > Debug Features
Support > Simulator Peripheral Support by Device** que la versión instalada
simula el PIC y las funciones necesarias. Si no las soporta, registra el caso
como **bloqueado**, no como aprobado.

### Generar el firmware

Desde la raíz del repositorio, en PowerShell, ajusta la ruta del pack y ejecuta:

```powershell
$picDfp = 'C:\ruta\Microchip.PIC16Fxxx_DFP.atpack'
$picTestDir = Join-Path $env:TEMP 'pyxpic-mplab-test'
New-Item -ItemType Directory -Force -Path $picTestDir | Out-Null
cargo run -p pyxpic-cli -- device from-dfp $picDfp PIC16F873A --out $picTestDir --force
cargo run -p pyxpic-cli -- build tests/mplab-x/pic16f873a_gpio.py --devices-dir $picTestDir -o "$picTestDir/pic16f873a_gpio.hex" --listing
Get-FileHash -Algorithm SHA256 "$picTestDir/pic16f873a_gpio.hex"
```

Detén la prueba si falla algún comando. Registra el commit de PyxPic
(`git rev-parse HEAD`), el hash del HEX y los datos de la plantilla. El listado
ayuda a localizar direcciones de instrucciones, pues el HEX no lleva símbolos
de depuración de Python.

### Ejecutar y observar

1. En MPLAB X crea un proyecto **Microchip Embedded > Prebuilt (Loadable Image)
   Project**, selecciona el HEX generado y el dispositivo **PIC16F873A**.
   Selecciona **Simulator** como herramienta del proyecto. Si el asistente no
   lo ofrece, selecciónalo después en las propiedades del proyecto.
2. Inicia la depuración y abre las ventanas de registros SFR, memoria de
   programa/desensamblado y estímulos. Configura el simulador a 4 MHz si la
   versión lo solicita. Ejecuta hasta que termine la inicialización y el
   programa esté en el bucle; usa pausa y el listado/desensamblado para
   identificarlo.
3. Comprueba `TRISA.0 = 1`, `TRISB.0 = 0` y los cuatro bits inferiores de
   `ADCON1` en `0110` o `0111`. Según la tabla 11-2 de la hoja de datos
   PIC16F87XA, ambos valores seleccionan entradas digitales. Registra el valor
   completo de los registros, no solo si parecen correctos.
4. Aplica un estímulo bajo a RA0, ejecuta varias iteraciones y pausa: observa
   `PORTA.0 = 0` y `PORTB.0 = 0`. Repite con RA0 alto: deben ser `1` y `1`.
   Repite bajo para confirmar la transición de vuelta. Usa estímulos sobre el
   pin RA0; escribir directamente PORTA no sustituye un estímulo externo.
5. Completa `resultado-plantilla.md` con valores, evidencia y cualquier
   diferencia. Si el simulador no permite estimular RA0 o no modela la función,
   registra **bloqueado** y explica la limitación.

No extrapolar este resultado a otros PIC: para cada familia y dispositivo hay
que comprobar su hoja de datos, soporte de simulación y configuración de
pines. Esta prueba no valida temporización, UART, interrupciones, oscilador
interno ni comportamiento eléctrico real; tampoco sustituye hardware.

Referencias de Microchip: [proyecto precompilado](https://developerhelp.microchip.com/xwiki/bin/view/software-tools/ides/x/projects/creating/prebuilt/),
[simulador y limitaciones de soporte](https://developerhelp.microchip.com/xwiki/bin/view/software-tools/ides/x/debugging/simulator/),
[hoja de datos PIC16F87XA, tabla 11-2](https://www.microchip.com/content/dam/mchp/documents/MCU08/ProductDocuments/DataSheets/39582C.pdf).
