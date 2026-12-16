# Guía del PC de banco (calibración con silicio)

Rama: **`calibracion/silicio`** (sale de `feat/simulador`). Todo el trabajo en el banco se commitea **en esta rama y se sube al remoto**; nada queda solo en el PC.
Las lagunas que se cierran aquí están en [docs/simulador-lagunas.md](../../docs/simulador-lagunas.md); el procedimiento de cada prueba, en su carpeta (`C20` … `C24`).

## 1. Preparar el PC (una vez)

```
git fetch origin
git switch calibracion/silicio
```

Lo que **no** está en el repositorio y hay que tener en ese PC:

| Qué | Para qué | Dónde se consigue |
|---|---|---|
| Rust (`cargo`) | compilar `pyxpic` y correr el verificador | https://rustup.rs |
| MPLAB XC8 (`xc8-cc` en el `PATH`; se usó la v4.00) | compilar los firmwares | Microchip |
| DFP `Microchip.PIC16Fxxx_DFP.1.9.176.atpack` | XC8 necesita el pack del PIC16F887 | https://packs.download.microchip.com ; `set PYXPIC_DFP=<ruta al .atpack>` (o déjalo en `~/.mchp_packs`) |
| Python 3 | `compilar.py` y `aplicar.py` | |
| K150 + MicroBrn | grabar el PIC | `docs/programador-k150.md` |
| DSO3D12, USB-serie, resistencias, fuente de 2,5 / 3,3 / 5,0 V | medir | cada prueba lista lo suyo |

Comprueba que todo funciona **antes** de medir nada:

```
python hardware/calibracion/compilar.py                      # compila las 7 variantes a hardware/calibracion/_hex/
cargo test -p pyxpic-sim-conformance --test calibracion      # el verificador y su simulador: debe dar 12 pruebas en verde
```

`compilar.py` imprime la palabra de configuración de cada hex: **WDTE debe salir OFF en C20–C23** (con el perro guardián encendido el LFINTOSC no se apaga al dormir y la prueba no mide lo que dice) y ON solo en C24.

## 2. Orden recomendado

| # | Prueba | Por qué en este orden |
|---|---|---|
| 1 | **C24** (WDT y HFINTOSC) | La más simple: solo el osciloscopio. Sirve para comprobar que el chip, la alimentación y la sonda están bien. Cada chip que tengas es una fila |
| 2 | **C20** (LFINTOSC tras SLEEP) | Primero la corrida B (da `Tcy`), luego la A. Ver la advertencia de `RB4` en su README |
| 3 | **C21** (OSCTUNE) | Solo frecuencia con puentes |
| 4 | **C23** (VOH/VOL) | Resistencias y multímetro; cuidado con la corriente (≥ 330 Ω a 5 V) |
| 5 | **C22** (ADC y SLEEP) | Necesita el adaptador USB-serie y el generador |

## 3. Por cada prueba

1. Grabar el `.hex` de `hardware/calibracion/_hex/` y **copiar el que grabaste** a `hardware/calibracion/Cxx-…/resultados/` (con la fecha en el nombre). Esa es la evidencia; el de `_hex/` se regenera.
2. Medir según el README de la prueba y rellenar `resultados/<PIC>-<AAAA-MM-DD>.json` copiando `plantilla.json` (**quitar** `"example": true`). Anotar marcado y código de fecha del chip, tensión, temperatura y ajustes del instrumento.
3. Verificar: `cargo test -p pyxpic-sim-conformance --test calibracion -- --nocapture`.
   - Verde: la medida es coherente con el datasheet (y, en C20, el simulador reproduce la latencia medida).
   - **Rojo en C22 con «el chip BORRA GO/DONE…»**: no es un error de la medida: el chip contradice al simulador. **No toques el JSON para que pase**: sube la medida tal cual y abre un issue; `crates/pyxpic-sim/src/adc.rs` se corrige después.
   - Rojo en cualquier otra: casi siempre es el montaje o un cursor mal puesto; el mensaje dice qué valor es imposible según el datasheet.
4. Llevar la medida al simulador (solo C20, C21, C23, C24): `python hardware/calibracion/aplicar.py hardware/calibracion/Cxx-…/resultados/<archivo>.json` imprime el parámetro; con `--write devices/pic16f887/electrical.json` lo añade con su cita a la medida.
5. Commit y subida **a esta rama**:

```
git add hardware/calibracion/Cxx-…/resultados devices/pic16f887/electrical.json
git commit -m "calibracion(Cxx): <PIC> <fecha>: <qué se midió y el resultado en una línea>"
git push origin calibracion/silicio
```

## 4. Qué se sube y qué no

- **Sí**: `resultados/*.json`, el `.hex` grabado, notas (`.md` con la plantilla `hardware/plantilla-resultado.md` si hay algo que contar) y `electrical.json` si se aplicó una medida.
- **No**: `hardware/calibracion/_hex/` (se regenera), ni cambios en `crates/` salvo que sea el arreglo que el verificador pide y eso se haga en un commit aparte con su explicación.
- Las identidades: el repositorio exige autor `yetto-tools` (ver `docs/identidades.md`).

## 5. Volver al desarrollo

Cuando una laguna queda medida, se actualiza su fila en `docs/simulador-lagunas.md` (estado «Cerrada», con número de capturas, chips y condiciones) y la rama `calibracion/silicio` se integra en `feat/simulador` con un pull request.
