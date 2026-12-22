# PyxPic · Instrucciones para implementar el sistema de pruebas y validación

**Encargo al agente implementador.** Construí un sistema que permita responder, para cada comportamiento del PIC y su circuito, qué se probó, contra qué referencia, en qué condiciones y con qué error. Empezá con el PIC16F887 y el experimento C23. El objetivo prioritario es descubrir montajes peligrosos que el simulador deja pasar y comprobar que las fallas eléctricas afectan al firmware.

**Primera entrega ejecutable:** V1, V2 y V3 aplicadas de extremo a extremo a C23. Implementá las correcciones y las pruebas, ejecutalas y entregá evidencia reproducible. Continuá con V4–V9 según sus dependencias. Si falta instrumental, prepará los ensayos, ejecutá las pruebas de software disponibles y registrá lo pendiente. Nunca inventes mediciones para completar una fase.

**Base de la revisión:** 22 de diciembre de 2026, rama local `auditoria/revision-fidelidad-hardware`, commit `73d9d06`. Durante la preparación de este documento M3r quedó en el commit local `ee65824`. Para V8 reutilizá `damage.rs`, `circuit_damage.rs` y L56. Las líneas, cantidades y estados son una fotografía de la revisión. Verificá la revisión actual antes de modificarla. Conservá los cambios ajenos y adaptá la implementación si algún hallazgo ya está resuelto. Este encargo no incluye publicar cambios, cambiar de cuenta ni manipular equipo físico sin autorización.

## 1. Qué corregir primero

Reproducí cada hallazgo antes de corregirlo. Agregá un caso que falle con el comportamiento defectuoso y que pase después de la corrección. Si ya se corrigió, identificá la prueba que lo protege. Los números de línea se refieren a la revisión indicada arriba.

| ID | Prioridad | Evidencia y problema | Criterio de cierre |
|---|---|---|---|
| A01 | Crítica | [calibracion.rs](../crates/pyxpic-sim-conformance/tests/calibracion.rs#L18) ignora plantillas y permite terminar con éxito sin datos. Las 14 pruebas pasaron aun cuando C20–C25 imprimieron «sin medidas». | Separar pruebas de los verificadores y resultados de banco. Sin datos reales, mostrar seis `NOT_MEASURED` y cero validaciones físicas aprobadas. Un archivo ilegible o inválido debe informarse como error. |
| A02 | Crítica | [aplicar.py](../hardware/calibracion/aplicar.py#L55) exporta mA. [pin.rs](../crates/pyxpic-sim/src/pin.rs#L139) interpola en A. La [prueba de curva](../crates/pyxpic-sim/tests/pin.rs#L92) etiqueta mA, pero introduce valores en A. Hay un factor 1.000 en el eje de corriente. | Probar el JSON generado realmente por Python y cargado por Rust. Normalizar unidades una sola vez. Rechazar unidades ambiguas. |
| A03 | Crítica | [circuit.rs](../crates/pyxpic-sim/src/circuit.rs) usa `driver_ohms` para construir la salida y calcular calor. Las curvas medidas se consultan en `driver_volts`. | Con el mismo HEX y carga, cambiar la curva debe cambiar la tensión de la red, la corriente y la potencia de forma coherente. Comprobar una lectura de firmware cuando corresponda. |
| A04 | Alta | C23 combina puntos de distintas VDD en una curva. [El procedimiento](../hardware/calibracion/C23-pines-voh-vol/README.md) y el generador describen ajustes distintos. `c23_check` aplica límites sin comprobar todas las condiciones. | Separar series por condiciones. Aplicar límites documentados solo donde correspondan. Alinear procedimiento, importador, motor y prueba. |
| A05 | Alta | [lockstep.rs](../crates/pyxpic-sim-conformance/tests/lockstep.rs) compara con el motor anterior. Ambos motores pueden compartir un error. | Conservar la comparación y añadir referencias independientes por fenómeno. Mostrar la primera divergencia y toda resincronización o exclusión. |
| A06 | Alta | [corpus.rs](../crates/pyxpic-sim-conformance/tests/corpus.rs#L95) admite al menos 70 comparaciones. En la ejecución revisada hubo 150 programas, 79 comparados, 69 rechazos del frontend, 2 de generación y 0 sin terminar. | Manifiesto por programa con resultado esperado, causa o código de diagnóstico y presupuesto de ciclos. Fallar ante una omisión nueva aunque se supere el mínimo global. |
| A07 | Alta | [ci.yml](../.github/workflows/ci.yml#L8) ejecuta pushes a `main` y `release`, PR y ejecución manual. Un push directo a `feat/simulador` sin PR queda fuera. | Cubrir esa rama y los PR. Conservar Linux y Windows. Publicar resultados y diferencias incluso si una prueba falla. |
| A08 | Alta | [monitor.rs](../crates/pyxpic-cli/src/monitor.rs#L556) crea `pyxpic_pic14::sim::Sim`. Una prueba de `CircuitSim` no acredita lo que ve el usuario del monitor. | Identificar el motor en cada ejecución. Exponer una ruta de validación que use el constructor real y probarla desde la CLI. No sustituir silenciosamente el motor anterior. |
| A09 | Crítica | [C20–C25](../hardware/calibracion/README.md) solo tenían plantillas en `resultados/`. Los HEX disponibles no son mediciones. | Registrar capturas físicas trazables de calibración y validación independiente. Hasta entonces mantener abierta la validación física de cada fenómeno. |

## 2. Primer experimento obligatorio · C23 de extremo a extremo

Usá [el firmware de referencia C23](../hardware/calibracion/C23-pines-voh-vol/referencia/c23_pin_load.c). RB0 selecciona el estado de RA0. Conservá el HEX y sus palabras de configuración. Para comparar simulador y placa usá **el mismo HEX** en ambos. La comparación de dos compiladores es otro experimento.

1. **Demostrar el error de unidades.** Generá en un directorio temporal esta entrada sintética de salida baja, a 5 V. Pasala por la función real `c23` de `aplicar.py` y el cargador real `ElectricalSpec`. Identificá el origen sintético fuera de la ruta de mediciones reales. No uses `--write` sobre el catálogo del usuario.

   | Resistencia desde VDD a RA0 | VOL | Corriente calculada |
   |---:|---:|---:|
   | 4.900 Ω | 0,10 V | 1 mA |
   | 2.400 Ω | 0,20 V | 2 mA |

   Para estos datos, con interpolación lineal a 0,0015 A, el resultado debe ser 0,15 V. El generador anterior devuelve `[[1.0,0.1],[2.0,0.2]]` en mA. El consumidor anterior consulta `0.0015` y cae en el primer punto. Añadí el caso simétrico para VOH, almacenando explícitamente si el eje Y es tensión absoluta o caída desde VDD. Verificá signos de corriente.

2. **Validar la importación.** Definí unidades estructuradas y conversión explícita a A, V, Ω, F y s en el motor. Si se conserva el formato anterior, añadí lectura compatible y diagnóstico para curvas antiguas mal etiquetadas. Rechazá series vacías, valores no finitos, resistencias no positivas, datos incompletos y mezclas incompatibles. Conservá repeticiones en bruto y agregalas antes de interpolar. Evitá ejes duplicados después del redondeo.
3. **Separar condiciones.** Probá series de 3,3 y 5 V con igual corriente y distinta caída. Conservá pin, sentido, VDD real, temperatura, muestra y revisión. Verificá que se elige la serie correcta. Declarar toda interpolación o extrapolación entre condiciones. Los puntos D080 y D090 de [Microchip, DS40001291H, p. 245](https://ww1.microchip.com/downloads/en/devicedoc/40001291h.pdf#page=245) corresponden respectivamente a 8,5 mA y −3 mA con VDD de 4,5 V para la condición industrial indicada. No extrapolar esas garantías a cualquier montaje.
4. **Probar el circuito.** Con los dos puntos sintéticos anteriores, una carga de 3.233,333 Ω a una fuente ideal de 5 V y la salida en bajo debe dar aproximadamente 1,5 mA y 0,15 V en régimen permanente. Aislá variaciones, fugas y tolerancias para esta prueba matemática. Contrastá con una segunda curva y con el modelo sin curva. Verificá la corriente de VSS, la disipación local y la ausencia de doble cómputo. Si el modelo usa otra aproximación, documentá y medí el error.
5. **Probar el efecto en firmware.** El firmware C23 permite verificar VOH/VOL. Para verificar la relectura de una salida, creá un segundo caso que lea PORT y guarde el bit en RAM. Elegí dos condiciones simuladas que queden claramente por debajo de VIL y por encima de VIH. Comprobá la lectura y una instrucción de lectura-modificación-escritura. En la zona indeterminada exigí un diagnóstico y evitá imponer un único bit como verdad física.
6. **Controles de sensibilidad.** Las pruebas deben fallar si se introduce un factor 1.000, se intercambian VOH/VOL, se ignora la curva en la red, se mezclan VDD o se sustituye la lectura del pin por el latch. Guardá la mutación, la prueba que la detectó y el resultado.
7. **Validación independiente.** Ajustá el modelo con una parte de las mediciones y evaluá otras cargas y otros ejemplares reservados. Mostrá las diferencias en mV y mA. Sin mediciones, solo pueden aprobarse el recorrido de software y los cálculos sintéticos.

**Salida mínima de la primera entrega:** un comando reproducible que ejecute C23, un informe JSON y otro legible, pruebas positivas y negativas, y un resultado físico explícito. La suite debe poder ejecutarse sin instrumentos. Una calibración sintética jamás debe convertirse en una cita `MEDIDA` del catálogo publicado.

## 3. Niveles de prueba y referencias independientes

| Nivel | Alcance | Referencia y evidencia exigida |
|---|---|---|
| N1 · Unitaria | Funciones, registros, unidades, límites y estados | Casos normales, extremos, entradas inválidas y fronteras exactas. |
| N2 · Matemática | Redes, transitorios, energía y temperatura | Solución analítica independiente, conservación de corriente y energía, convergencia al reducir el paso. |
| N3 · Documental | Especificaciones del PIC, módulos y erratas | Documento, revisión, página, parámetro, condiciones y aplicabilidad al silicio. Distinguir típico de límite garantizado. |
| N4 · Diferencial | Comparación entre motores y programas | Motor anterior para regresión, MPLAB X SIM para instrucciones compatibles y ngspice para redes equivalentes. Versionar estímulos, modelos y exclusiones. |
| N5 · Integración | Desde el archivo de entrada hasta el efecto observable | Mismo HEX, configuración, circuito, estímulos y semilla. Verificar tensiones, tiempos, registros, diagnóstico y resultado visible en CLI. |
| N6 · Hardware real | Comparación con silicio independiente | Capturas originales, incertidumbre, identificación del chip, condiciones del montaje y error de predicción. |
| N7 · Robustez y fallas | Montajes defectuosos, tolerancias y averías | Parejas correcto/defectuoso, controles negativos y restauración. Separar riesgo, daño respaldado e inyección de fallas. |
| N8 · Regresión y rendimiento | Estabilidad a lo largo del tiempo | Repetir casos históricos, medir tiempo, memoria, subpasos y resultados por versión con cargas comparables. |

Mantené un resultado por nivel. El éxito de N1–N5 no acredita N6. Aprovechá el [ejemplo de MPLAB X](../tests/mplab-x/resultado-pic16f873a-gpio.md) como antecedente de automatización. Ese ejemplo usa PIC16F873A y solo cubre GPIO. Para el PIC16F887 verificá primero el soporte de cada periférico. En ngspice usá idéntica topología, modelos, condiciones iniciales y estímulos, y compará las formas de onda en los mismos instantes. Los modelos compartidos pueden compartir errores.

## 4. Banco de experimentos

Reutilizá los protocolos C20–C25 de [hardware/calibracion](../hardware/calibracion/README.md). Para los nuevos, escribí el protocolo antes de obtener resultados. Cada uno debe incluir esquema, estado inicial, estímulo, instrumento, observables, fórmula de comparación, tolerancia, incertidumbre y condición de parada.

| ID | Experimento | Resultado que registrar |
|---|---|---|
| C20 | Arranque del LFINTOSC | Latencia desde despertar y dispersión. |
| C21 | OSCTUNE | Frecuencia por ajuste y condiciones. |
| C22 | ADC durante SLEEP | GO, ADIF, ADRES y estado de reanudación. |
| C23 | GPIO bajo carga | VOH, VOL, VDD en el encapsulado y corriente por pin. |
| C24 | WDT y oscilador | Período, frecuencia y dispersión entre chips. |
| C25 | Autolazo | Informes de EUSART, SPI y lectura-modificación-escritura. |
| C26 | Umbrales digitales | Transición ascendente y descendente por función TTL o Schmitt. |
| C27 | Pull-up interno | Corriente frente a tensión. |
| C28 | Capacidad y flancos GPIO | Tiempos de subida y bajada, incluida la carga de la sonda. |
| C29 | BOR | Profundidad y duración de la caída, reset y PCON. |
| C30 | Encendido con rampa | POR, PWRT y primer marcador observable. |
| C31 | Desacoplo | VDD mínima y recuperación ante el mismo cambio de carga. |
| C32 | Alimentación parásita | Voltaje residual y corriente de inyección. Mantener virtual si no hay una condición física autorizada y documentada. |
| C33 | ADC e impedancia | Error en LSb por tiempo de adquisición. |
| C34 | ADC y cambio de canal | Influencia de la carga previa sobre ADRES. |
| C35 | ADC con condensador externo | Carga inicial, intercambio y tiempo de establecimiento. |
| C36 | Referencia variable | Código por fase del estímulo y validez del modelo SAR. |
| C37 | UART con desviación de frecuencia | Bytes, inicio, FERR, OERR y corrupción sin bandera. |
| C38 | I²C con cargas RC | Cruces de umbral, tiempos de subida, ACK, estado MSSP y corriente por participante. |
| C39 | SPI con carga capacitiva | Retardos, datos capturados, BF y colisiones. |
| C40 | PWM bajo carga | Período y ciclo efectivo en el nodo físico. |
| C41 | Timer0 y Timer1 | Pulsos altos, bajos y períodos por configuración y preescalador. |
| C42 | Interrupciones | Latencia, flancos reconocidos y eventos simultáneos. |
| C43 | Consumo frente a reloj | IDD por frecuencia, origen del reloj, VDD y temperatura. |
| C44 | Consumo en SLEEP | IPD y módulos habilitados. |
| C45 | Consumo por periférico | Diferencia al activar cada módulo frente a la misma base. |
| C46 | Consumo durante reset | Corriente, estado del reloj y causa de reset. |
| C47 | Calentamiento normal | Potencia y temperatura del encapsulado frente al ambiente. |
| C48 | Enfriamiento | Curva y constantes de tiempo por encapsulado y montaje. |
| C49 | Carga pulsante | Energía acumulada, enfriamiento y temperatura con cargas dentro de especificación. |
| C50 | Variabilidad | Distribución por ejemplar, lote, revisión y condiciones. |

**Prioridad de banco:** C23 primero. Después aprovechá las demás pruebas existentes y priorizá C26–C31. Continuá con periféricos y, finalmente, consumo y térmica. En el banco empleá cargas limitadas y condiciones de operación documentadas. Reservá cortos directos, sobrevoltajes, destrucción y fallas en cascada para simulación e inyección. Una temperatura de cápsula medida no acredita por sí sola la temperatura interna de unión.

**Separación de muestras:** si hay cinco PIC16F887, proponé A, B y C para calibrar, D y E para validar. Mantené el conjunto de validación fuera del ajuste, incluidos sus lotes y archivos. Guardá al menos diez capturas por punto según el protocolo existente, o documentá cualquier excepción como evidencia preliminar. Con menos ejemplares, informá el alcance real. Repetir diez veces sobre un chip no equivale a medir diez chips. Si se ajusta el modelo usando datos reservados, se necesita una nueva muestra independiente.

## 5. Pruebas preventivas de montaje

Ejecutá cada escenario con el mismo HEX y semilla. Primero el control correcto, después un solo defecto y finalmente la corrección. Compará la primera divergencia eléctrica, el primer síntoma en firmware y el diagnóstico. Registrá red, pin, referencia, instante, magnitud, límite y origen del dato. Si se inyectó una avería permanente, comprobá su persistencia hasta sustituir el componente.

| Control | Defecto virtual | Evidencia esperada |
|---|---|---|
| LED con resistencia | Retirar resistencia | Corriente calculada y alerta si supera el límite de la pieza. |
| I²C operativo | Retirar todos los pull-ups de SDA | Ausencia de subida válida y efecto en el protocolo según el estado inicial. |
| I²C operativo | Aumentar capacitancia | Cambio de flancos y de muestreo, incluso si aún hay ACK. |
| Pulsador polarizado | Retirar polarización efectiva | Entrada flotante, incertidumbre y repetibilidad por semilla. |
| Fuente estable | Aumentar impedancia | Caída de VDD y reset solo si se cumplen sus condiciones. |
| PIC con desacoplo | Retirar condensador | Cambio transitorio. Probar una carga suave que no produzca reset. |
| Sensor ADC conectado | Desconectarlo | Lectura condicionada por carga previa y fugas. Distinguirla de masa. |
| UART compatible | Cambiar niveles eléctricos | Diagnóstico de compatibilidad según ambos dispositivos, aunque llegue el byte. |
| Salidas independientes | Conectarlas con estados opuestos | Contención, corriente individual y total. Control adicional con alta impedancia. |
| Módulo alimentado | Desconectar alimentación | Evaluar alimentación inversa con y sin protecciones. |
| Circuito funcional | Inyectar una avería de pin | Recalcular la red, verificar propagación, reset, corte de alimentación y sustitución. |

Separá claramente el modo preventivo, la inyección intencional y una predicción física con respaldo. No convertir una violación de máximo absoluto en una destrucción automática. No atribuir tiempos ni probabilidades de daño a una referencia que no los contiene.

## 6. Comparador, métricas y decisiones

Definí las tolerancias antes de abrir las mediciones reservadas. Estas son metas iniciales de ingeniería para discutir y ajustar con evidencia. No son garantías de Microchip ni resultados ya obtenidos.

| Magnitud | Objetivo inicial en casos definidos |
|---|---|
| Instrucciones documentadas y ciclos deterministas | Coincidencia total en el estado especificado y cero ciclos de diferencia. |
| Red resistiva ideal | Error relativo máximo de 0,1 %. |
| RC analítico | Error máximo de 1 % de la amplitud del escalón. |
| Tensión GPIO | Error absoluto máximo de 100 mV. |
| Frecuencia externa conocida | Error relativo máximo de 0,1 %. |
| ADC calibrado | Error absoluto medio ≤ 2 LSb. Indicar resolución y referencia. |
| Tiempo de subida I²C | Error relativo ≤ 10 %, midiendo entre los mismos umbrales. |
| Consumo activo | Error relativo ≤ 15 % por condición. |
| Temperatura del encapsulado | Error absoluto ≤ 5 °C en condiciones comparables. |

Para cada magnitud informá error firmado, error absoluto, media absoluta, máximo, cantidad de muestras y condiciones del peor caso. Usá tolerancia absoluta cerca de cero. Compará señales temporales desde un disparo común sin desplazar las trazas para ocultar latencia. Registrá flancos perdidos o adicionales. En fenómenos variables compará distribuciones por chip y condición.

**Regla propuesta para mediciones:** con error absoluto E, incertidumbre combinada U y tolerancia T en la misma unidad, aceptar si E + U ≤ T, fallar si E − U > T y marcar inconcluso en la zona intermedia. Documentar cómo se obtuvo U, con qué cobertura y si incluye sonda, resolución, tolerancia y repetibilidad. Si no puede estimarse, no declarar precisión demostrada. Para límites unilaterales usá la desigualdad correspondiente.

| Estado | Significado |
|---|---|
| `PASS` | Evidencia suficiente y criterio cumplido para el nivel evaluado. |
| `FAIL` | Divergencia demostrada o evidencia malformada. Indicar la causa. |
| `NOT_MEASURED` | Falta medición física. |
| `INCONCLUSIVE` | Incertidumbre o datos insuficientes para decidir. |
| `UNSUPPORTED` | El fenómeno o la referencia no están disponibles. |
| `OUT_OF_SPEC` | Condición fuera de garantías. Evaluar por separado si se emitió el diagnóstico correcto. |
| `REGRESSION` | Una capacidad acreditada dejó de cumplir el criterio. Enlazar resultado previo y actual. |

Para alertas de riesgo publicá verdaderos positivos, falsos positivos, verdaderos negativos, falsos negativos e indeterminados por familia de defecto. Calculá sensibilidad y tasa de falsas alarmas, mostrando numeradores y denominadores. Mantené visibles los casos sin evaluación. **Un falso negativo crítico reproducible en el conjunto de referencia bloquea la aceptación del cambio.** Una evaluación incompleta nunca debe presentarse como «circuito seguro».

## 7. Organización y automatización

Reutilizá `pyxpic-sim-conformance` y el formato de C20–C25. Separá validación e importación de parámetros. La siguiente estructura es una propuesta y se puede adaptar si el repositorio ya cubre alguna responsabilidad.

```text
hardware/calibracion/                   # C20–C50, protocolos y datos de ajuste
hardware/validacion/pic16f887/
    experimentos/                       # definición y criterios versionados
    mediciones/                         # capturas reservadas para validación
    referencias/                        # resultados externos y su procedencia
    resultados/                         # comparaciones reproducibles
hardware/instrumentos/                  # capacidades e incertidumbre
hardware/protocolos/                    # procedimientos comunes
crates/pyxpic-validation/src/
    experiment.rs   compare.rs   metrics.rs
    uncertainty.rs  evidence.rs  report.rs
docs/matriz-validacion.md
docs/simulador-lagunas.md
docs/resultados-validacion/
```

Cada experimento necesita un identificador estable, versión de esquema y vínculo con la laguna correspondiente. Registrá PIC, encapsulado, lote, revisión si se conoce, identificador de muestra, rol de los datos, fecha, firmware y hash del HEX, fusibles, esquema, componentes, valores reales, instrumento y ajustes, VDD, temperatura, estímulos, semilla, motor, commit, procedencia de parámetros, capturas, observables, tolerancia, incertidumbre, resultado esperado, resultado medido, diferencias y estado por nivel. Si hay modificaciones locales, identificá también el estado del árbol. Guardá los datos originales separados de los derivados.

El importador debe rechazar plantillas como evidencia real, experimentos vacíos, unidades incompatibles, identificadores duplicados, datos sin origen y reutilización de muestras reservadas para ajustar. Los informes deben poder regenerarse sin editar a mano los resultados. Una misma entrada debe producir los mismos valores salvo metadatos de ejecución.

### Interfaz de destino

Estos comandos son **propuestos**, no se presupone que existan. Empezá por un recorrido mínimo para C23 y extendelo al resto.

```bash
pyxpic validate run --device PIC16F887
pyxpic validate run --test C23
pyxpic validate compare --test C23
pyxpic validate regressions
pyxpic validate report
pyxpic validate coverage
```

El informe debe indicar qué ejecutó, qué omitió y por qué, con enlaces a trazas y diferencias. Mostrá por separado el total de verificaciones de software y el número de experimentos físicos con evidencia independiente. El denominador de cobertura sale del manifiesto, incluidos los pendientes.

### Integración continua

- **Por cambio:** formato, Clippy, pruebas del workspace, validación de paquetes, manifiesto del corpus, casos sintéticos, unidades, recorridos de integración, reproducción de capturas versionadas y regresiones. Conservar la compilación y las pruebas de CLI existentes.
- **Periódicamente:** mutaciones dirigidas a las zonas críticas, barridos de frecuencia, tolerancias y semillas, comparaciones externas disponibles y rendimiento. Para cada mutación registrar archivo, operación, prueba y estado. Una superviviente sin demostración sigue pendiente.
- **En banco:** identificar hardware, capturar y preservar originales, ejecutar el mismo HEX y comparar sin recalibrar automáticamente. Guardar un informe nuevo si cambia el modelo. La ausencia de instrumentos no debe romper una construcción normal ni pasar como validación física.
- **Al aceptar una capacidad física:** exigir la evidencia N6 definida para esa capacidad. Un trabajo específico de validación física debe informar la falta de datos y evitar publicar un aprobado en ese caso.

Comandos de partida existentes, ejecutados desde la raíz del repositorio:

```bash
cargo test --locked -p pyxpic-sim-conformance --test calibracion -- --nocapture
cargo test --locked -p pyxpic-sim-conformance --test corpus -- --nocapture
cargo test --locked -p pyxpic-sim --test pin --test circuit --test circuit_i2c
cargo test --locked -p pyxpic-sim -p pyxpic-sim-conformance -p pyxpic-simapi -p pyxpic-device
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
```

## 8. Orden de ejecución y entrega

| Fase | Prioridad | Trabajo y evidencia para cerrar |
|---|---|---|
| V1 | Inmediata | Reproducir A01–A09. Corregir unidades, series y uso de curvas en C23. Separar resultados físicos y de software, fijar corpus y cobertura de CI. A05, A08 y A09 se cierran al completar sus referencias, ruta de usuario y mediciones. |
| V2 | Inmediata | Manifiesto versionado, unidades, trazabilidad y separación de muestras. Probar entradas válidas, corruptas, vacías, duplicadas y plantillas. |
| V3 | Inmediata | Comparador y recorrido C23 completo desde CLI. Informes JSON y legible con errores, incertidumbre y resultados por nivel. |
| V4 | Alta | Integrar referencias independientes para al menos un caso digital con MPLAB X y uno eléctrico con ngspice. Registrar versiones, entradas y primera divergencia. |
| V5 | Alta | Ejecutar C20–C25 en placa, empezando por C23. Documentar discrepancias y medir en muestras reservadas. |
| V6 | Alta | Ejecutar C26–C42. Incluir controles correctos y defectuosos, y casos con comunicación exitosa pero riesgo eléctrico. |
| V7 | Alta | Ejecutar C43–C50. Separar potencia interna y externa, temperatura medida y estimada, datos típicos y máximos. |
| V8 | Alta | Validar los diagnósticos y la persistencia de fallas con M3r. Presentar matriz de errores y límites de lo que puede predecirse. |
| V9 | Posterior | Extender a otros PIC solo con perfiles, referencias y resultados por dispositivo. No heredar la calificación del PIC16F887. |

**Formato de entrega del agente:** informar revisión inicial y final, archivos modificados, hallazgos reproducidos, pruebas que fallaban antes y pasan después, comandos y totales, diferencias respecto de referencia, mediciones físicas efectivamente utilizadas, pendientes y bloqueos. Actualizar [las lagunas del simulador](simulador-lagunas.md) con evidencia por caso. No cerrar una laguna experimental con datos sintéticos.

El primer hito se cumple cuando se puede demostrar que una curva de calibración válida cambia la respuesta del circuito en la magnitud esperada, que una curva defectuosa dispara una prueba y que la ausencia de hardware queda visible en el informe.
