# C23 · Tensión de salida de un pin con carga (VOH/VOL reales) · PIC16F887

**Laguna L8.** El datasheet da dos puntos (VOL ≤ 0,6 V a 8,5 mA, D080; VOH ≥ VDD − 0,7 V a −3 mA, D090; DS40001291H p.245, a VDD = 4,5 V) y la **curva solo como gráfica**.
El modelo de pines del simulador (M3) necesita `R_salida(VDD)` y la forma de la curva. Esta prueba la mide con resistencias y el multímetro del DSO3D12.

## Montaje

- PIC16F887, VDD estable y medida **en el chip** (la fuente cae con la carga). Puntos: 5,0 V y 3,3 V.
- **RA0 (pin 2)** es la salida bajo prueba. **RB0 (pin 33)** elige su nivel con un puente: a VDD → RA0 sale en 1; a GND → en 0.
- Carga: para **VOH**, resistencia de RA0 a GND; para **VOL**, de RA0 a VDD. Valores: 10 kΩ, 4,7 kΩ, 2,2 kΩ, 1 kΩ, 680 Ω, 470 Ω, 330 Ω (≥ 330 Ω a 5 V: ≤ 15 mA, dentro del máximo absoluto de 25 mA por pin; no bajar de ahí).
- Multímetro del DSO3D12 (600 mV…600 V, ±(0,5 % + 3)) entre RA0 y GND (VOH) o entre VDD y RA0 si prefieres medir la caída.

## Procedimiento

1. Firmware `referencia/c23_pin_load.c`.
2. Sin carga, anota VOH y VOL (y VDD). Con cada resistencia: espera 5 s, anota `V(RA0)` y `VDD`. Mide el valor real de cada resistencia con el mismo multímetro si tienes forma, o anota su tolerancia nominal.
3. No mantengas cargas de más de 10 mA más de unos segundos (calienta el chip; deja enfriar).
4. Rellena el JSON (plantilla en `resultados/plantilla.json`): `device` (`PIC16F887`), `origin` (`physical` para una captura de banco, `synthetic` para pruebas de software), `firmware` (`file` y `sha256` del HEX con que se midió: obligatorio si es física; se compara con `_hex/C23-pin-carga.hex`), `role` (`calibration` ajusta el modelo, `validation` lo evalúa sin ajustarlo), `sample` (el ejemplar: una muestra no puede tener los dos roles), `instrument`, `u_volts` (incertidumbre expandida de la tensión, opcional) y una entrada por punto con `level` (`"high"` o `"low"`), `r_ohm`, `v_pin`, `vdd`. Cada repetición es una entrada (se agregan con la mediana).

## Validez

`calibracion.rs` comprueba cada punto con la corriente `I = V/R` **contra el datasheet** solo a la VDD en que el datasheet lo da (4,5 V, p. 245): si `I ≤ 3 mA` en alto, `V ≥ VDD − 0,7` (D090); si `I ≤ 8,5 mA` en bajo, `V ≤ 0,6` (D080). A otra VDD no hay límite del datasheet que exigir y no se extiende la garantía. Un punto fuera es un chip defectuoso, un montaje mal medido o un dato mal anotado.

## Cómo entra al simulador

`aplicar.py` agrega las repeticiones (mediana por nivel, VDD y resistencia) y escribe **una serie por VDD** en la tabla `curves` de `electrical.json` (`dc.vol_vs_iol@5.00V`, `dc.voh_vs_ioh@3.30V`...) con las unidades explícitas: la corriente en `A` y la tensión en `V` (VOL, tensión del pin) o `V_below_VDD` (VOH, caída desde VDD). El simulador rechaza cualquier otra etiqueta, una serie sin VDD en el nombre, puntos no finitos o con la corriente sin crecer. El circuito usa la serie de la VDD que tenga (±0,05 V); a otra VDD **no interpola** y vuelve al modelo de Thevenin del datasheet.

## Cómo se valida

`pyxpic validate run --test C23` ajusta el modelo con los archivos `calibration`, lo evalúa contra los `validation` (tolerancia de 100 mV, regla `E + U ≤ T` → `PASS`, `E − U > T` → `FAIL`, entre medias `INCONCLUSIVE`) e informa `NOT_MEASURED` si no hay datos reales. Informe JSON con `--json archivo`.
