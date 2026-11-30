# Depuración

**Estado: etapas 1 (información de depuración) y 2 (fidelidad del simulador) hechas.** El depurador (VS Code, paso a paso, registros) son las etapas siguientes y **todavía no existe**.

## `--debug` y el archivo `.pyxpicdbg`

```
pyxpic build programa.py --debug          # también .bas y .c
pyxpic asm programa.s -mcpu=16F887 --debug
```

Además de `programa.hex` se escribe `programa.pyxpicdbg`. El `.hex` es **idéntico** con y sin `--debug`: se depura el mismo código que se graba.

Es un JSON (versión 1; agregar campos no cambia la versión):

| Campo | Contenido |
|---|---|
| `device`, `clock_hz`, `hex`, `files` | el chip, el reloj (`null` en ensamblador), el `.hex` y las rutas completas de los fuentes |
| `lines` | `[inicio, fin, archivo, línea]`: qué línea produjo cada tramo de direcciones de programa (`fin` no incluido) |
| `functions` | `name`, `start`, `end`, `interrupt`. En ensamblador, cada etiqueta de código |
| `variables` | `name`, `function` (`null` si es global), `address` (9 bits), `bytes`, `signed`, `bool`, `kind` (`global`, `array`, `parameter`, `local`) y `live` |

**`live`:** los locales y parámetros comparten RAM (`docs/backend-pic14.md`, «Solapamiento»). `live` son los tramos de programa donde su byte contiene su valor; fuera de ellos un depurador debe decir «no disponible». `null` significa siempre válido (globales, arreglos y ensamblador). Es conservador: solo cuenta como válido mientras el programa todavía va a usar el valor.

**Límites**
- Las marcas son por sentencia. Las rutinas de apoyo (`*`, `//`, `%`), las tablas y el arranque no tienen línea.
- En C, el código de funciones definidas en un encabezado `.h` se atribuye al archivo principal.
- Los temporales del compilador no aparecen.
- En BASIC las variables son globales.

Comprobado en `crates/pyxpic-cli/tests/debug.rs`: el `.hex` de todos los ejemplos no cambia, y en Python, BASIC, C y ensamblador el simulador, parado en una línea, tiene en las direcciones indicadas los valores esperados.

## El simulador como chip entero

`Sim::new` es el simulador que usan las pruebas del compilador: los puertos son registros planos y las interrupciones solo se fuerzan. `Sim::device` (el que usará el depurador) añade lo que ocurre en el chip:

| Qué | Detalle |
|---|---|
| Interrupciones | Saltan solas con `GIE` y la bandera y su habilitación puestas (TMR0/1/2, INT, cambio en PORTB, ADC, EEPROM, UART, CCP, comparadores, MSSP) |
| Pines | Salida: el latch. Entrada: lo que se ponga con `set_input` o `schedule_input` (en un ciclo dado), o el pull-up del PORTB, o 0. Un pin analógico lee 0 |
| Señales externas | INT por el flanco de `INTEDG`, cambio según `IOCB`, relojes externos de Timer0 y Timer1, captura CCP |
| CCP | Captura y comparación (el PWM ya estaba) |
| SLEEP | Despierta con cualquier interrupción habilitada, con o sin `GIE`; el ADC con reloj FRC sigue convirtiendo |
| Perro guardián | `WDTE` de la palabra de configuración o `SWDTEN`, `WDTCON` y preescalador; reinicia conservando la RAM, o despierta |
| Pila | `call_stack()`; avisa del desbordamiento y del retorno sin llamada (`board().warnings`) |

**Comparado con el simulador de MPLAB X 6.35**
- Tiempo de las interrupciones de Timer0 (con y sin preescalador) y Timer2: instrucciones ejecutadas antes del salto y ciclos, exactos. Los valores medidos quedan en `interrupt_timing_is_the_one_measured_in_mplab`.
- Con `PYXPIC_TEST_MDB` (ruta de `mdb.bat`), `matches_the_mplab_simulator` compara W, STATUS, RAM y ciclos de cinco programas (interrupciones, pines, pila y comparación CCP). Tarda unos 11 minutos.

**Sin comparar con MPLAB** (siguen el datasheet): interrupciones por pines y su latencia, SLEEP, perro guardián y captura.

**No simulado:** reinicios por MCLR o brown-out, despertar por la UART o ULPWU, la compuerta de Timer1, el apagado automático del PWM mejorado y el arranque del oscilador al despertar.

