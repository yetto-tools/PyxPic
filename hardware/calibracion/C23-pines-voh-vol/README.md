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
4. Rellena el JSON: una entrada por punto con `level` (`"high"` o `"low"`), `r_ohm`, `v_pin`, `vdd`.

## Validez

`calibracion.rs` comprueba cada punto con la corriente `I = V/R` **contra el datasheet**: si `I ≤ 3 mA` en alto, `V ≥ VDD − 0,7` (D090); si `I ≤ 8,5 mA` en bajo, `V ≤ 0,6` (D080). Un punto fuera es un chip defectuoso, un montaje mal medido o un dato mal anotado.

## Cómo entra al simulador

`aplicar.py` ajusta `V = VDD − I·Rout` (alto) y `V = I·Rol` (bajo) por mínimos cuadrados por tensión y escribe la tabla `curves` de `electrical.json` (`dc.voh_vs_ioh`, `dc.vol_vs_iol`) con cita a la medida.
