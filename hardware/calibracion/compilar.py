#!/usr/bin/env python3
"""Compila todos los firmwares de calibración (C20..C24) con el XC8 real y deja los .hex en hardware/calibracion/_hex/ (no se versionan).

Uso:   python hardware/calibracion/compilar.py            (desde la raíz del repo)
Requisitos: MPLAB XC8 (xc8-cc en el PATH), el DFP PIC16Fxxx (.atpack) y Rust (cargo) o un `pyxpic` ya compilado.
  - DFP: `PYXPIC_DFP=<ruta al Microchip.PIC16Fxxx_DFP.*.atpack>` (descarga: https://packs.download.microchip.com) o déjalo en ~/.mchp_packs.
  - Binario: `PYXPIC=<ruta a pyxpic>`; si no se indica se usa `cargo run -q -p pyxpic-cli --`.

Después de grabar cada .hex con el K150, **copia el que grabaste a resultados/** de su prueba y anota su nombre en el JSON (regla de docs/pruebas-hardware.md).
"""
import os, pathlib, subprocess, sys

RAIZ = pathlib.Path(__file__).resolve().parents[2]
AQUI = RAIZ / "hardware" / "calibracion"
SALIDA = AQUI / "_hex"

# (prueba, fuente, opciones extra, nombre del hex)
TRABAJOS = [
    ("C20-lfintosc-arranque", "c20_wake.c", [], "C20-A-marcador"),
    ("C20-lfintosc-arranque", "c20_wake.c", ["-DCLKOUT_RUN"], "C20-B-clkout"),
    ("C21-osctune", "c21_osctune.c", [], "C21-osctune"),
    ("C22-adc-sleep", "c22_adc_sleep.c", [], "C22-adc-sleep"),
    ("C23-pines-voh-vol", "c23_pin_load.c", [], "C23-pin-carga"),
    ("C24-wdt-oscilador", "c24_wdt.c", [], "C24-A-wdt"),
    ("C24-wdt-oscilador", "c24_wdt.c", ["-DCLKOUT_RUN"], "C24-B-clkout"),
]


def comando_base():
    p = os.environ.get("PYXPIC")
    return [p] if p else ["cargo", "run", "-q", "-p", "pyxpic-cli", "--"]


def palabra_config(hex_path):
    """CONFIG1 del PIC16F887 (dirección de palabra 0x2007 = byte 0x400E), para comprobar de un vistazo FOSC y WDTE."""
    for linea in hex_path.read_text().splitlines():
        if linea.startswith(":02400E00") or linea.startswith(":04400E00"):
            datos = linea[9:-2]
            return int(datos[2:4] + datos[0:2], 16)
    return None


def main():
    SALIDA.mkdir(exist_ok=True)
    fallos = 0
    print(f"{'hex':<18} {'CONFIG1':<8} FOSC  WDTE")
    for prueba, fuente, extra, nombre in TRABAJOS:
        salida = SALIDA / f"{nombre}.hex"
        cmd = comando_base() + ["build", str(AQUI / prueba / "referencia" / fuente), "-mcpu=16F887", *extra, "-o", str(salida)]
        r = subprocess.run(cmd, cwd=RAIZ, capture_output=True, text=True, encoding="utf-8", errors="replace")
        if r.returncode != 0 or not salida.exists():
            fallos += 1
            print(f"{nombre:<18} ERROR\n{r.stdout[-600:]}{r.stderr[-600:]}")
            continue
        c = palabra_config(salida)
        fosc = {4: "INTRC_NOCLKOUT", 5: "INTRC_CLKOUT"}.get(c & 7, str(c & 7)) if c is not None else "?"
        print(f"{nombre:<18} {c:#06x}  {fosc:<15} {'ON' if c & 8 else 'OFF'}" if c is not None else f"{nombre:<18} sin palabra de configuración")
    print(f"\nHex en {SALIDA}" + ("" if not fallos else f"  ({fallos} con error)"))
    return 1 if fallos else 0


if __name__ == "__main__":
    sys.exit(main())
