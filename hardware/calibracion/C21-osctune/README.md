# C21 · Frecuencia del HFINTOSC según OSCTUNE · PIC16F887

**Laguna L3.** El datasheet (p.68) dice que `TUN<4:0>` es un entero en complemento a dos de 5 bits (`01111` = frecuencia máxima, `10000` = mínima, `00000` = calibrado de fábrica) y que el cambio **no se señala**, pero **no da cuántos hercios mueve cada paso**.
El simulador hoy no modela OSCTUNE (avisa al escribirlo). Esta prueba da la curva `f(TUN)` para modelarlo.

## Montaje

- PIC16F887 con 100 nF, MCLR a 10 kΩ, VDD fija (5,0 V y 3,3 V).
- **CLKOUT (RA6, pin 14) → CH1** del DSO3D12 (frecuencia automática, ±0,01 %). A 4 MHz sale FOSC/4 = 1 MHz.
- **Puentes en RB0..RB4** (pines 33..37): el valor de OSCTUNE es `PORTB & 0x1F`; pull-up interno activado, así que sin puente = 1 y un puente a GND = 0. Cambiar el puente cambia OSCTUNE al instante.

## Procedimiento

1. Firmware `referencia/c21_osctune.c` (`FOSC = INTRC_CLKOUT`).
2. Para cada valor de la lista: `0x00, 0x01, 0x02, 0x04, 0x08, 0x0F, 0x10, 0x11, 0x18, 0x1C, 0x1E, 0x1F` espera 3 s a que la lectura de frecuencia se estabilice y anota `f` (≥ 5 lecturas por punto).
3. Repite a 5,0 V y 3,3 V. Si se puede, un segundo chip.
4. Rellena el JSON.

## Validez

La curva debe ser **monótona** en el orden con signo (`0x10` = −16 … `0x1F` = −1, `0x00` = 0, `0x01` … `0x0F` = +15); si no lo es, el montaje o el chip falla. A `0x00` debe caer dentro de la tolerancia del datasheet (`osc.hfintosc_*pct_mhz`).

## Cómo entra al simulador

`aplicar.py` calcula el paso medio en ppm por unidad de TUN (`osc.osctune_ppm_per_step`) y la tabla completa; el modelo de OSCTUNE usará esa tabla (laguna L3).
