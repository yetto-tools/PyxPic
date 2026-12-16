# C24 · Periodo real del perro guardián y frecuencia real del HFINTOSC · PIC16F887

**Laguna L9.** El datasheet da el WDT como `TWDT` = 10 / 16 / 29 ms a 5 V (parámetro 31, p.253) y el HFINTOSC con ±1 %, 2 % o 5 % según tensión y temperatura (OS08, p.250).
El simulador usa el valor típico; para el perfil `Sampled` (cada chip distinto) hace falta **cuánto se aparta un chip real** de esos valores. Esta prueba da la distribución con los chips que tengas.

## Montaje

- PIC16F887, VDD estable (3,3 V y 5,0 V), 100 nF, MCLR a 10 kΩ.
- **CH1 → RA0 (pin 2)**; **CH2 → RA6 (pin 14)** solo en la corrida de oscilador.

## Procedimiento

1. **WDT** (compilación normal, `referencia/c24_wdt.c`): el programa conmuta `RA0` en cada reinicio por el perro guardián, así que el **periodo de RA0 es 2 · TWDT**. En el DSO3D12 usa la medición automática de **período** (promedio de ≥ 10 ciclos) con base de tiempos 10 ms/div. Anota ese periodo de RA0 en `ra0_period_s`; TWDT = periodo / 2 (nominal 16,5 ms, así que RA0 ≈ 33 ms).
2. **Oscilador** (compilar con `-DCLKOUT_RUN`): mide la **frecuencia** de CLKOUT en RA6 (nominal 1 MHz = 4 MHz / 4) con la medición automática; ≥ 10 lecturas.
3. Repite a 3,3 V y 5,0 V y, si se puede, a otra temperatura. **Cada chip distinto es una fila**: marcado y código de fecha.
4. Rellena el JSON.

## Validez

TWDT debe caer dentro de 10 a 29 ms (datasheet, −40…+85 °C, 5 V) y la frecuencia de CLKOUT dentro de la banda de tolerancia que corresponda a VDD y temperatura; un valor fuera indica chip defectuoso o medida mala.

## Cómo entra al simulador

`aplicar.py` resume la dispersión (media y desviación por tensión) para `calibration.rs` (perfil de chip real) y, si se pide, para fijar los límites del sorteo `Sampled`.
