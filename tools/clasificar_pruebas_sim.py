#!/usr/bin/env python3
"""Clasifica las pruebas que usan el simulador viejo (`pyxpic_pic14::sim::Sim`) según lo que necesitan del motor.

Uso: python tools/clasificar_pruebas_sim.py > docs/simulador-clasificacion-pruebas.md

Categorías (un archivo cae en la más restrictiva que use):
  nucleo    solo `read/write/step/run_until/halted/cycles/pc/w`: ya corre en los dos motores por `SimApi`.
  pines     usa `set_input/schedule_input/pin_level`, `Sim::device` o `board`: espera al modelo de pines (M3).
  atajos    usa atajos del simulador viejo (`uart_feed`, `adc_inputs`, `i2c`, `spi`, `eeprom`, `interrupt()`...): se traduce a pines/formas de onda
            o se queda con el motor viejo.
"""
import glob, re, os, sys
sys.stdout.reconfigure(encoding="utf-8")

ATAJOS = [r"\.uart_feed9?\(", r"\.uart_tx\b", r"\.uart_violations", r"\.adc_inputs", r"\.adc_violations", r"\.i2c\b", r"\.spi\b", r"\.eeprom\b", r"\.eeprom_violations",
          r"\.eeprom_write_ns", r"\.interrupt\(\)", r"\.timer_events", r"\.pwm_events", r"\.fosc_hz", r"\.core_only", r"\.call_stack\("]
PINES = [r"\.set_input\(", r"\.schedule_input\(", r"\.pin_level\(", r"\.pin\(", r"Sim::device", r"\.board\(", r"\.port_value\("]

rows = []
for path in sorted(glob.glob("crates/*/tests/*.rs") + glob.glob("crates/*/src/**/*.rs", recursive=True)):
    src = open(path, encoding="utf-8").read()
    if not re.search(r"Sim::(new|device)\b", src) or "pyxpic_pic14" not in src and "crate::sim" not in src and "pyxpic-pic14" not in path and "pic14" not in path:
        continue
    if "/src/" in path and not path.endswith("monitor.rs"):
        continue
    n = len(re.findall(r"#\[test\]", src))
    if n == 0:
        continue
    pines = [p for p in PINES if re.search(p, src)]
    atajos = [p for p in ATAJOS if re.search(p, src)]
    cat = "atajos" if atajos else ("pines" if pines else "nucleo")
    rows.append((cat, path, n, sorted({re.sub(r"\|\(|\.", "", p) for p in atajos + pines})))

tot = {"nucleo": 0, "pines": 0, "atajos": 0}
for cat, _, n, _ in rows:
    tot[cat] += n
print("# Clasificación de las pruebas que usan el simulador viejo\n")
print("Generado por `tools/clasificar_pruebas_sim.py`. Una prueba cuenta en la categoría de su archivo (la más restrictiva de lo que use).\n")
print("| Categoría | Pruebas | Qué pasa con ellas |\n|---|---:|---|")
print(f"| nucleo | {tot['nucleo']} | Solo usan la API común: corren (o pueden correr) en los dos motores con `SimApi`. |")
print(f"| pines | {tot['pines']} | Esperan el modelo de pines (M3): `PinApi` aún no la implementa el motor nuevo. |")
print(f"| atajos | {tot['atajos']} | Usan atajos del simulador viejo (colas de bytes de UART, `adc_inputs`, esclavos I2C virtuales...): se traducen a formas de onda en pines o se quedan con el motor viejo. |")
print(f"\nTotal: {sum(tot.values())} pruebas en {len(rows)} archivos.\n")
for cat in ("nucleo", "pines", "atajos"):
    print(f"## {cat}\n")
    print("| Archivo | Pruebas | Usa |\n|---|---:|---|")
    for c, path, n, uses in rows:
        if c == cat:
            print(f"| `{path}` | {n} | {', '.join(uses) if uses else '—'} |")
    print()
