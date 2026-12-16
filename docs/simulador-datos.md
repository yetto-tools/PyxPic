# Datos del simulador

El simulador (rama `feat/simulador`) no tiene valores escritos en el código: los lee de `devices/<chip>/`. Además de los seis archivos del Device Pack hay tres más, que se cargan por separado (`crates/pyxpic-device/src/sim_data.rs`) porque un PIC10 o un PIC18 todavía no tiene el pack completo.

| Archivo | Qué trae | Cómo se obtiene |
|---|---|---|
| `simregs.json` | Por registro: dirección, valor tras POR, valor tras MCLR, acceso por bit, máscara de bits implementados, nombres de bit. Cualquier arquitectura: `16c5x` (baseline), `16xxxx` (gama media), `18xxxx` (PIC18). | Se genera del EDC del DFP: `pyxpic device from-dfp <atpack\|carpeta> <PIC>... --simregs`. No toca los demás archivos del pack. |
| `electrical.json` | Límites y características eléctricas del datasheet. | A mano, desde el PDF. **Cada valor lleva su cita**. |
| `errata.json` | La errata publicada del chip por revisión de silicio. | A mano, desde el documento de errata de Microchip. |

## `simregs.json`

- Patrón de reset de 8 caracteres, del bit 7 al 0: `0`/`1` valor, `x` desconocido (el simulador lo sortea con la semilla), `u` no cambia, `q` depende de la condición, `-` no implementado.
- `access`: `r` solo lectura, `w` solo escritura, `n` lectura y escritura, `c` borrable, `s` activable, `-` no implementado.
- `core_registers`: los que no tienen dirección de datos (WREG, STKPTR y, en baseline, `TRIS` y `OPTION`, que se escriben con sus propias instrucciones).
- Los espejos de registros entre bancos siguen en `memory.json`; `simregs.json` solo lista cada registro en la dirección que declara el EDC.

Están generados: PIC10F200/202/206, PIC12F675/683, PIC16F628A/887, PIC18F45K22 y PIC18F2550.

## `electrical.json`

`{schema_version, chip, doc, params, curves}`. Cada parámetro:

```json
"dc.vol_v": {"unit": "V", "max": 0.6, "conditions": "IOL = 8,5 mA, VDD = 4,5 V",
             "cite": {"doc": "DS40001291H", "page": 245, "table": "17.5 DC Characteristics D080"}}
```

- Al menos uno de `min`, `typ`, `max`; unidad obligatoria; `cite.doc` y `cite.page` obligatorios (la página es la impresa en el documento). Una prueba (`every_electrical_json_has_a_citation_for_each_value`) falla si falta una cita.
- Un valor que el datasheet no da **no se pone**. Lo que el simulador necesite y no esté aquí se anota como pendiente, no se inventa.
- Los valores de `typ` son de diseño, no probados (el datasheet lo dice en cada tabla): el simulador usa `min` y `max` como límites de la muestra de cada chip.

Claves usadas hasta ahora (prefijos): `abs_max.*` (máximos absolutos), `dc.*` (niveles, fugas, pull-up, VOL/VOH, capacidad), `thermal.*` (θJA por encapsulado), `osc.*` (oscilador interno), `reset.*` (WDT, PWRT, OST, BOR, MCLR), `adc.*` (resolución, errores).

- Las tensiones relativas a VDD van como `xVDD` (fracción) más, si hace falta, un `_offset_v`: VIH TTL con VDD bajo es `0,25 VDD + 0,8 V`, así que son `dc.vih_ttl_frac_vdd` y `dc.vih_ttl_offset_v`.
- `dc.voh_drop_v` es la caída máxima desde VDD (el datasheet escribe `VOH mín. = VDD − 0,7 V`).
- `abs_max.vpin_over_vdd_v` es el exceso máximo sobre VDD (`VDD + 0,3 V`).

El simulador usa hoy, entre otras: `osc.lfintosc_khz` y `reset.twdt_ms` (perro guardián), `osc.hfintosc_start_5v_us` y `osc.twarm_tosc` (cambio de frecuencia del oscilador interno). Para el ADC: `adc.tad_*` (tabla 17-11), `adc.tcnv_tad`, `adc.tgo_tosc`, `adc.chold_pf`, `adc.ric_kohm`, `adc.rss_kohm_5v/2v` (modelo de entrada, figura 9-4 y ecuación 9-1), `adc.eoff_lsb`, `adc.egn_lsb`, `adc.eil_lsb` (errores). Si falta una clave, el simulador usa un valor por omisión y lo dice en `System::warnings`; no inventa en silencio.

Hechos: PIC16F887 (DS40001291H) y PIC16F628A (DS40044G). Pendiente: las curvas VOH/VOL contra corriente (`curves`), que el datasheet da como gráficas y hay que leer de la figura.

## `errata.json`

`{schema_version, chip, doc, errata: [{id, module, title, revisions, summary, workaround, effect, cite}]}`. `revisions` son las revisiones de silicio afectadas (`["*"]` si todas). `effect` es la clave del efecto que el simulador sabe aplicar; sin ella la errata se lista pero no cambia la simulación.

Estado: el esquema, el cargador y las pruebas existen; **ningún chip tiene todavía `errata.json`**. Cada entrada debe salir del documento de errata original de Microchip con su página, no de copias de terceros.
