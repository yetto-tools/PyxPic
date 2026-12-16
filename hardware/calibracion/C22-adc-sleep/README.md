# C22 · ADC y SLEEP en plena conversión · PIC16F887

**Laguna L5 (lo que el datasheet no dice).** DS40001291H 9.2.4 (p.102) dice que, con un reloj distinto del FRC, SLEEP **aborta** la conversión y **apaga el módulo** (ADON sigue en 1), y que con FRC y ADIE = 0 el módulo se apaga al terminar.
**No dice en qué estado queda `GO/DONE`** tras el aborto, ni si el módulo vuelve a convertir sin más al despertar. El simulador deja GO en 1 y avisa (`System::warnings`, "prueba T22/C22"). Esta prueba lo resuelve.

## Montaje

- PIC16F887 a 5,0 V (4 MHz interno). **AN0 (RA0, pin 2)** a VDD/2 con un divisor de 10 kΩ + 10 kΩ (impedancia de fuente 5 kΩ < 10 kΩ recomendado).
- **Generador del DSO3D12 → RB4 (pin 37)**, onda cuadrada de 2 Hz, 2,5 V (cada flanco despierta).
- **Adaptador USB-serie**: RC6/TX (pin 25) → RX del adaptador, GND común; 9600 8N1, terminal que muestre **hexadecimal**.

## Procedimiento

1. Firmware `referencia/c22_adc_sleep.c`. Recorre cuatro escenarios en bucle (ver el encabezado del archivo).
2. Por cada escenario el PIC envía 6 bytes: `A5, escenario, ADCON0, ADRESH, ADRESL, PIR1`. Registra **al menos 5 vueltas completas**.
3. Interpretación:
   - `ADRESH/ADRESL` = `5A 5A` → no hubo resultado nuevo; ≈ `80 00`..`80 40` → convirtió (VDD/2 → 512).
   - `ADCON0` bit 1 (GO/DONE): `0x43`/`0xC3` = GO sigue en 1; `0x41`/`0xC1` = GO en 0.
   - `PIR1` bit 6 = ADIF.
4. Rellena el JSON con la lista de eventos (un objeto por informe).

## Qué cierra

- Escenario 1: ¿GO queda en 1 tras el aborto? ¿hay ADIF? (el simulador: GO = 1, sin ADIF; si el chip muestra GO = 0, hay que cambiar `adc.rs`.)
- Escenario 2/3: ¿convierte dormido con FRC? ¿cuándo se pone ADIF según ADIE? (el simulador: sí, ADIF sube siempre y con ADIE = 1 despierta.)
- Escenario 4: aborto por programa y nueva conversión inmediata: ¿la conversión que sigue es válida (2 TAD de espera, 9.2.3)?

El verificador `calibracion.rs` **falla** si la medida contradice la suposición del simulador (GO = 1 tras el aborto): es el aviso de que hay que corregir `crates/pyxpic-sim/src/adc.rs`.
