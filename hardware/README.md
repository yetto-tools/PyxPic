# Pruebas en hardware

Plan, reglas y criterios: [docs/pruebas-hardware.md](../docs/pruebas-hardware.md).

Regla corta: **primero** el comportamiento en MPLAB XC8 o PIC-AS (referencia), grabado y medido; **después** el mismo comportamiento en PyxPic, con el mismo programador e instrumento; luego se comparan.

```
hardware/
  Txx-nombre/
    referencia/    código de XC8 (C) o PIC-AS (.s)
    pyxpic/        el mismo comportamiento en PyxPic
    resultados/    <PIC>-<fecha>.md (plantilla-resultado.md) y los .hex grabados
```

Calibración del **simulador** con silicio real (no son pruebas PyxPic-contra-XC8): [calibracion/](calibracion/README.md) y el registro de lagunas en [docs/simulador-lagunas.md](../docs/simulador-lagunas.md).

Hecho: **T01** (parpadeo, PIC16F887): ambas versiones compilan; falta grabarlas y medirlas.

Ejemplo de aplicación (no es una prueba del plan): reloj con PIC12F675 y TM1637, programa en C para XC8 con oscilador interno de 4 MHz.
Diagrama de montaje: [diagramas/reloj-tm1637-675.svg](diagramas/reloj-tm1637-675.svg) (`python hardware/diagramas/generar_reloj.py`). Probado por el autor: con una
resistencia de 10 kΩ de GP3 a +5 V el botón de horas funciona; sin ella, GP3 flota (no tiene pull-up interno) y las horas cambian solas.
