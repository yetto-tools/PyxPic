# C20 · Arranque en frío del LFINTOSC tras SLEEP · PIC16F887

**Laguna L1.** El datasheet da el arranque del HFINTOSC (OS10: 3 / 6 / 11 µs a 5 V) pero **no el del LFINTOSC de 31 kHz** cuando está apagado, y el simulador (MPLAB X incluido) lo cuenta como 0 más la sincronización del conmutador.
En el chip, con el LFINTOSC como reloj del sistema y el perro guardián, el BOR y el PWRT apagados, **SLEEP lo apaga** (DS40001291H 4.5.3, p.69) y al despertar hay que esperar a que vuelva.
`osc.lfintosc_start_us` de `electrical.json` es el parámetro que este test llena; mientras falte, el simulador usa 0 y lo dice en `System::warnings`.

**Qué se mide:** la latencia `L` = flanco que despierta → primer reloj de instrucción. Es lo que el simulador toma como retardo desde el evento (`System::wake_delay_ps`).

## Montaje (PIC16F887, DIP40) — corrige el planteamiento de "RB0/INT"

| Qué | Pin | Nota |
|---|---|---|
| Generador del DSO3D12 (onda cuadrada, **10 Hz**, 2,5 V) | **RB4, pin 37** | Entrada TTL con interrupción por cambio (IOCB4). **No usar RB0/INT**: es Schmitt Trigger (p.19) y a 3,3 V no dispara con 2,5 V |
| CH1 del DSO3D12 | RB4, pin 37 (el mismo nodo) | Referencia de tiempo `t = 0` |
| CH2 — corrida A | **RA0, pin 2** (marcador del código) | |
| CH2 — corrida B | **RA6, pin 14** (CLKOUT = FOSC/4 = 7,75 kHz) | compilar con `-DCLKOUT_RUN` |
| VDD / VSS | pines 11 y 32 / 12 y 31, con 100 nF junto al chip | Fuente estable: 2,5 V, 3,3 V y 5,0 V |
| MCLR | 10 kΩ a VDD | MCLRE = ON |

El generador **no debe superar VDD + 0,3 V** en RB4 (máximo absoluto, p.239): a 2,5 V de VDD la salida de 2,5 V está en el límite; añade una resistencia de 1 kΩ en serie.

## Firmware

`referencia/c20_wake.c`. Dos compilaciones: **A** (marcador, `FOSC = INTRC_NOCLKOUT`) y **B** (`-DCLKOUT_RUN`, `FOSC = INTRC_CLKOUT`). En las dos: `WDTE = OFF`, `PWRTE = OFF`, `BOREN = OFF`, `OSCCON = 0x01` (31 kHz como reloj),
IOC en RB4, `GIE = 0` (despierta sin saltar al vector). Antes de dormir espera RB4 en bajo y lee `PORTB`, para que el siguiente flanco de subida sea el que despierte.

La instrucción tras `SLEEP` y el `BSF PORTA,0` del marcador se ejecutan a 129 µs por ciclo, así que el marcador sube **1,75 ciclos después del primer reloj** (un `NOP` completo más 0,75 de ciclo del `BSF`):

```
L (corrida A) = Δt_marcador − 1,75 · Tcy         con Tcy = 129 µs medido en la corrida B (periodo de CLKOUT)
L (corrida B) ≈ Δt_primer_flanco_CLKOUT − (0 a 1) · Tcy      (el primer flanco de CLKOUT cae en un punto desconocido del ciclo: da una cota)
```

## Procedimiento

0. Comprueba el generador: 2,5 V de amplitud reales en RB4 con el chip conectado; sin ruido.
1. Opcional pero recomendable: mide la corriente de reposo en `SLEEP` (resistencia de 100 Ω en serie con VDD, multímetro del DSO3D12 en 600 mV: 1 mV = 10 µA). Con `WDTE = OFF` debe bajar a unos pocos µA; si no baja, algo mantiene el LFINTOSC encendido y la prueba no sirve.
2. DSO3D12: CH1 y CH2 en 2 V/div, DC, sonda ×10; base de tiempos **500 µs/div** (ventana de 6 ms); disparo en CH1, flanco de subida, nivel **1,2 V**, modo **Single**; posición del disparo al 10 % para ver la línea base.
3. **Corrida B** (primero: da `Tcy`): arma el Single, deja que llegue el flanco, captura. Mide con los cursores: `Δt` del flanco de CH1 al primer flanco de subida de CH2, y el periodo de CLKOUT (debe ser ≈129 µs). 10 capturas.
4. **Corrida A**: igual, con CH2 en RA0: `Δt` del flanco de CH1 a la subida de RA0. 10 capturas.
5. Repite en **2,5 V, 3,3 V y 5,0 V**, y a otra temperatura (aire frío/calor suave) si se puede.
6. **Persistencia** (Persistence ∞, 20 µs/div, disparo Normal) sobre CLKOUT justo después del flanco: ¿el primer periodo es distinto de los siguientes? Anota si hay un primer ciclo largo o corto (prueba C del procedimiento original).
7. Rellena `resultados/<PIC>-<fecha>.json` (plantilla) y guarda el `.hex` de cada corrida.

## Cómo entra al simulador

`python hardware/calibracion/aplicar.py hardware/calibracion/C20-lfintosc-arranque/resultados/<archivo>.json` imprime el fragmento de `electrical.json`:
`osc.lfintosc_start_us` con `min`/`typ`/`max` = mínimo, mediana y máximo de las `L`, y su cita a la medida. Después de aplicarlo, `cargo test -p pyxpic-sim-conformance --test calibracion` comprueba que el simulador reproduce la latencia medida.
