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

## Qué falta (V4 abierto)

1. Ejecutar un caso del **PIC16F887** en MPLAB X SIM (instrucciones, registros, ciclos, interrupciones): necesita un equipo con MPLAB X. El guion se genera con `mdb::script`; la evidencia se compara con `first_mismatch`. Registrar versión del IDE, DFP y SHA-256 del HEX.
2. Ejecutar la comparación RC (y resistiva, y con la capacidad del pin) contra ngspice real: instalar ngspice y ejecutar `pyxpic validate external`.
3. Interrupciones y ciclos en la comparación con `mdb` (hoy solo registros y pines).
4. La comparación con el motor anterior (`lockstep.rs`, A05) sigue siendo regresión, no independencia.
