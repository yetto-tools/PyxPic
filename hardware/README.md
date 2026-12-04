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

Hecho: **T01** (parpadeo, PIC16F887): ambas versiones compilan; falta grabarlas y medirlas.
