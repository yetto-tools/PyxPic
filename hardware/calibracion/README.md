# Calibración del simulador con silicio real

Estas pruebas **no comparan PyxPic con XC8** (eso son las `Txx` de `hardware/`). Miden el **chip** para cerrar las lagunas que el datasheet deja abiertas y de las que depende el simulador
(`docs/simulador-lagunas.md`). Cada prueba produce un archivo `resultados/<PIC>-<AAAA-MM-DD>.json` que el simulador **lee**: `crates/pyxpic-sim-conformance/tests/calibracion.rs`
lo valida contra el datasheet, y `aplicar.py` convierte la medida en el parámetro de `devices/<chip>/electrical.json` (con cita a la medida, no a una página inventada).

| Id | Laguna | Qué mide | PIC | Equipo |
|---|---|---|---|---|
| [C20](C20-lfintosc-arranque/) | L1 | Latencia del flanco de despertar al primer reloj con el LFINTOSC apagado (SLEEP) | PIC16F887 | DSO3D12 (CH1, CH2, generador) |
| [C21](C21-osctune/) | L3 | Frecuencia del HFINTOSC según OSCTUNE | PIC16F887 | DSO3D12 (frecuencia automática) |
| [C22](C22-adc-sleep/) | L5 | Estado de GO/DONE y de ADRES tras un SLEEP en plena conversión | PIC16F887 | USB-serie + generador |
| [C23](C23-pines-voh-vol/) | L8 | Tensión de un pin de salida con carga resistiva (curva VOH/VOL) | PIC16F887 | DSO3D12 (multímetro), resistencias |
| [C24](C24-wdt-oscilador/) | L9 | Periodo real del perro guardián y frecuencia real del HFINTOSC (dispersión entre chips) | PIC16F887 | DSO3D12 (período, frecuencia) |
| [C25](C25-autolazo/) | L35, L25, L31 | EUSART (ruptura, autobaudios, despertar), SPI con BF = 1 y RMW sobre un pin flotante, con el chip midiéndose a sí mismo | PIC16F887 | USB-serie y tres puentes |

## Reglas comunes

1. **Una medida sin chip identificado no vale.** Anota el marcado exacto (`PIC16F887-I/P`, código de fecha) y, si el programador lo da, el `DEVID/REV` leído con el K150. La revisión de silicio entra en la errata.
2. **Mínimo 10 capturas por punto** (tensión, temperatura) y, si se puede, **3 chips** distintos: la dispersión entre chips es dato, no ruido.
3. Sondas en **×10**, tierra corta al `VSS` del chip, nunca ×1 sobre `OSC1/OSC2`/`CLKOUT` (la capacidad de la sonda cambia el arranque del oscilador). Anota los ajustes (base de tiempos, V/div, acoplamiento, nivel y flanco de disparo).
4. **Primero comprueba el instrumento**: el generador del DSO3D12 trae 2,5 V de amplitud, pero compruébalo en pantalla (nivel alto y bajo reales, con la carga del pin) antes de fiarte. La entrada que despierta tiene que **cruzar su umbral**:
   `RB0/INT` es **Schmitt Trigger** (DS40001291H tabla 1-2, p.19): con VDD = 3,3 V pide VIH = 0,8·VDD = 2,64 V (D041, p.245) y **los 2,5 V del generador no la disparan**. Por eso estas pruebas despiertan con
   **interrupción por cambio en `RB4`** (entrada TTL: VIH = 0,25·VDD + 0,8 V = 1,63 V a 3,3 V, D040A).
5. El firmware es **C de XC8** y se compila con el DFP local (`PYXPIC_DFP=<atpack> pyxpic build <archivo>.c -mcpu=16F887 [-DCLKOUT_RUN]`); se graba con el K150. El `.hex` grabado va en `resultados/`.
6. No se escribe «parece que arranca rápido»: se escribe la medida con su incertidumbre (la resolución del cursor, la fase del reloj) y el archivo JSON.

## Formato de los resultados (JSON)

Todas las plantillas están en `resultados/plantilla.json`. Campos comunes: `test`, `chip` (marcado), `silicon_rev` (si se conoce), `date`, `vdd_v`, `temp_c`, `instrument`, `notes`, y los datos propios de la prueba.
Un archivo con `"example": true` es una plantilla y los verificadores lo ignoran.
