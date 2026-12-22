# V4 · referencias independientes (22 de diciembre de 2026)

Las referencias externas y analíticas se informan **aparte** de las mediciones físicas (`pyxpic validate external`; en el JSON, `external_references`). Ninguna cuenta como validación física.

## Estado

| Referencia | Estado hoy | Por qué |
|---|---|---|
| Solución cerrada de un RC (10 kΩ, 1 nF, 5 V) | **PASS** (N2) | 21 muestras, error máximo 4,8 mV frente a una tolerancia de 50 mV (1 % del escalón). Los controles negativos (capacidad ×0,5 y ×2) divergen en los primeros µs y el primer instante de divergencia se informa. |
| ngspice | **UNSUPPORTED** | No está instalado en este equipo. El adaptador (lista de conexiones, ejecución en lote, lectura de `wrdata`) está escrito y probado **sin la herramienta** (generación y lectura de archivos); no se ha ejecutado contra un ngspice real. |
| MPLAB X SIM (`mdb`) | **UNSUPPORTED** | No está instalado en este equipo. Hay generador de guion, lector de la evidencia de `mdb` y comparador byte a byte con primera diferencia, probados con la evidencia real del repositorio. |
| Evidencia de `mdb` del PIC16F873A (GPIO) | **UNSUPPORTED** | Se lee (4 fases) pero no es comparable: el PIC16F873A no tiene datos de simulación (`simregs.json`) en el repositorio y el HEX recompilado ya no tiene el SHA-256 registrado. |

## Qué hay

* `trace.rs`: trazas validadas (finitas, tiempos crecientes), interpolación, primer instante de divergencia, error máximo y medio, muestras sin referencia (`INCONCLUSIVE`), y comparación de flancos (perdidos, añadidos, polaridad, desplazamiento máximo). Los retardos no se compensan.
* `ngspice.rs`, `mdb.rs`, `external.rs`: adaptadores y registro de resultados con su tipo (`analytic` o `external-simulator`).
* CI: el paso de pruebas guarda su salida y, con `if: always()`, se publica un artefacto `evidencia-<plataforma>` con el informe de validación (JSON y texto), las referencias externas, el manifiesto del corpus, el commit y la versión de Rust, incluso si una prueba falla.

## Caso del PIC16F887 para MPLAB X SIM (escrito, sin ejecutar contra MPLAB X)

* Programa a mano en palabras (25 instrucciones y CONFIG 0x20F4/0x3EFF): ALU (ADDWF, SUBWF, STATUS), SFR (OPTION_REG, INTCON), espera con DECFSZ, Timer0 con prescaler 1:2, T0IF y una interrupción real con ISR en 0x0004. `mdb::case_hex()` lo escribe como HEX de Intel determinista (el SHA-256 identifica la evidencia en cualquier equipo).
* Seis fases (9, 6, 100, 300, 1000 y 3000 instrucciones), con nueve lecturas por fase: variables 0x20-0x24, TMR0, STATUS, INTCON y OPTION_REG. Los ciclos se contrastan a través de TMR0 y de la cuenta de interrupciones.
* `pyxpic validate mdb-export --out DIR` escribe el HEX y el guion para ejecutarlos en otro equipo. `pyxpic validate external` ejecuta `mdb` si está (variables `MDB` y `MDB_DFP_VERSION`; plazo de 300 s; sin entrada estándar) o lee la evidencia de otro equipo (`tests/mplab-x/evidencia-mdb-pic16f887-nucleo.txt` y `.meta` con `hex_sha256`, `mplab_x`, `dfp`, `tool`, `commit`).
* Clasificación: sin `mdb` ni evidencia → `UNSUPPORTED`; `mdb` instalado que falla, se cuelga o deja una salida ilegible o incompleta → `FAIL`; evidencia de otro HEX → `INCONCLUSIVE`; coincidencia exacta → `PASS`; diferencia → `FAIL` con fase y registro.
* **Hipótesis H-stepi (sin evidencia real de MPLAB X SIM):** PyxPic cuenta la entrada a la interrupción dentro de la instrucción en curso (`System::step`: una instrucción, o la entrada a la ISR con ella). Se supone que `stepi N` de `mdb` avanza el mismo número de instrucciones y que el ciclo de reconocimiento de la interrupción no cuenta como una instrucción aparte. Si no es así, la primera diferencia aparecerá en las fases con interrupciones (la cuarta en adelante: cuenta en 0x21 y TMR0) y habrá que decidir la convención con la evidencia real en la mano; hasta entonces no se da por buena ninguna de las dos.
* Valores que da el simulador de PyxPic (referencia a contrastar, no verdad): ver `mdb::sim_sections`.
* No se leen ciclos ni el PC de `mdb` porque no se ha confirmado el comando en una ejecución real.

## Qué falta (V4 abierto)

1. **Ejecutar** el caso del PIC16F887 en MPLAB X SIM y registrar la evidencia (ver arriba): necesita un equipo con MPLAB X.
2. Ejecutar la comparación RC (y resistiva, y con la capacidad del pin) contra ngspice real: instalar ngspice y ejecutar `pyxpic validate external`.
3. Leer ciclos y PC de `mdb` una vez confirmados los comandos en una ejecución real.
4. La comparación con el motor anterior (`lockstep.rs`, A05) sigue siendo regresión, no independencia.

## Mutaciones del caso del PIC16F887 (18, ejecutadas una a una en secuencia)

16 mueren. Una (la 0, registros de 7 palabras en lugar de 8 en el HEX) sobrevivió y reveló una carencia: nada fijaba el HEX exacto; ahora la prueba fija su SHA-256 y el tamaño de los registros. Una (la 11, quitar `stdin(null)` al lanzar `mdb`) es **equivalente en las pruebas**: solo cambia el comportamiento si `mdb` abre una consola interactiva atada a una terminal, y el arnés de pruebas ya hereda una entrada nula. Queda sin prueba, con la protección en el código. La mutación 2 (`if false` en el cambio de segmento del HEX) se «mata» colgando el escritor en un bucle infinito; el ejecutor de mutaciones ahora tiene plazo y cierra el árbol de procesos.
