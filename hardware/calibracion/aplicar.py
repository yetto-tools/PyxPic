#!/usr/bin/env python3
"""Convierte un archivo de resultados de calibración en los parámetros de devices/<chip>/electrical.json.

Uso:  python hardware/calibracion/aplicar.py hardware/calibracion/C20-lfintosc-arranque/resultados/PIC16F887-2026-12-20.json

No modifica nada: imprime el fragmento JSON para pegarlo (o `--write devices/pic16f887/electrical.json` para añadirlo). Cada valor lleva una cita a la MEDIDA
(doc = «MEDIDA <prueba> <chip> <fecha>», página 1, y en `table` cuántas capturas y a qué tensión y temperatura): no se inventa una página de datasheet.
"""
import json, statistics, sys

TCY_LF_US = 4e6 / 31000.0  # ciclo de instrucción a 31 kHz


def cite(r, what):
    return {"doc": f"MEDIDA {r['test']} {r.get('chip', r.get('chips', [{}])[0].get('chip', '?'))} {r['date']}", "page": 1, "table": what}


def stats(xs):
    xs = sorted(xs)
    return min(xs), statistics.median(xs), max(xs)


def c20(r):
    tcy = r.get("tcy_us", TCY_LF_US)
    ls = []
    for c in r["captures"]:
        if c["run"] == "A":
            ls.append(c["wake_to_marker_us"] - 1.75 * tcy)  # el marcador sube 1,75 ciclos después del primer reloj
        elif c["run"] == "B":
            ls.append(c["wake_to_first_clkout_us"] - 0.5 * tcy)  # el primer flanco de CLKOUT cae en un punto desconocido del ciclo: se toma el centro
    mn, md, mx = stats(ls)
    return {"osc.lfintosc_start_us": {"unit": "µs", "min": round(mn, 1), "typ": round(md, 1), "max": round(mx, 1),
            "conditions": f"Del flanco de despertar al primer reloj, LFINTOSC apagado en SLEEP, VDD = {r['vdd_v']} V, {r['temp_c']} °C",
            "cite": cite(r, f"{len(ls)} capturas, mediana")}}


def c21(r):
    pts = []
    for p in r["points"]:
        t = p["osctune"]
        pts.append([t - 32 if t >= 16 else t, statistics.median(p["clkout_hz"]) * 4])  # FOSC = 4 · CLKOUT
    pts.sort()
    f0 = next((f for t, f in pts if t == 0), None)
    out = {"osc.osctune_hz_vs_tun": {"x": "TUN<4:0> con signo", "y": "Hz (FOSC)", "points": pts, "conditions": f"VDD = {r['vdd_v']} V, {r['temp_c']} °C", "cite": cite(r, f"{len(pts)} puntos")}}
    if f0:
        steps = [(f - f0) / f0 * 1e6 / t for t, f in pts if t != 0]
        out["osc.osctune_ppm_per_step"] = {"unit": "ppm", "typ": round(statistics.median(steps), 0), "conditions": "paso medio relativo a TUN = 0", "cite": cite(r, f"{len(steps)} puntos")}
    return out


def c22(r):
    return {"_resumen": [{"escenario": e["scenario"], "GO": bool(e["adcon0"] & 2), "ADIF": bool(e["pir1"] & 0x40), "resultado_nuevo": e["adresh"] != 0x5A} for e in r["events"]]}


def c23(r):
    hi = sorted([[p["vdd"] - p["v_pin"], p["v_pin"] / p["r_ohm"] * 1e3, p["v_pin"]] for p in r["points"] if p["level"] == "high"], key=lambda x: x[1])
    lo = sorted([[p["v_pin"], (p["vdd"] - p["v_pin"]) / p["r_ohm"] * 1e3, p["v_pin"]] for p in r["points"] if p["level"] == "low"], key=lambda x: x[1])
    out = {}
    if len(hi) >= 2:
        out["dc.voh_vs_ioh"] = {"x": "mA (corriente que entrega)", "y": "V (caída desde VDD)", "points": [[round(i, 3), round(d, 3)] for d, i, _ in hi], "cite": cite(r, f"{len(hi)} puntos")}
    if len(lo) >= 2:
        out["dc.vol_vs_iol"] = {"x": "mA (corriente que absorbe)", "y": "V", "points": [[round(i, 3), round(v, 3)] for v, i, _ in lo], "cite": cite(r, f"{len(lo)} puntos")}
    return out


def c24(r):
    out = {}
    wdt = [x / 2 * 1000 for c in r["chips"] for x in c.get("ra0_period_s", [])]
    clk = [x for c in r["chips"] for x in c.get("clkout_hz", [])]
    if wdt:
        mn, md, mx = stats(wdt)
        out["reset.twdt_ms.measured"] = {"unit": "ms", "min": round(mn, 2), "typ": round(md, 2), "max": round(mx, 2), "cite": cite(r, f"{len(wdt)} medidas, {len(r['chips'])} chips")}
    if clk:
        mn, md, mx = stats(clk)
        out["osc.hfintosc_measured_hz"] = {"unit": "Hz (CLKOUT = FOSC/4)", "min": round(mn), "typ": round(md), "max": round(mx), "cite": cite(r, f"{len(clk)} medidas, {len(r['chips'])} chips")}
    return out


HANDLERS = {"C20": c20, "C21": c21, "C22": c22, "C23": c23, "C24": c24}


def main():
    sys.stdout.reconfigure(encoding="utf-8")  # Windows: la consola usa cp1252 y «µ» no sale
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    if not args:
        print(__doc__)
        return 2
    r = json.load(open(args[0], encoding="utf-8"))
    if r.get("example"):
        print("es una plantilla (\"example\": true): rellénala antes de aplicarla")
        return 1
    frag = HANDLERS[r["test"]](r)
    if "--write" in sys.argv:
        path = sys.argv[sys.argv.index("--write") + 1]
        spec = json.load(open(path, encoding="utf-8"))
        spec["params"].update({k: v for k, v in frag.items() if not k.startswith("_") and "points" not in v})
        spec.setdefault("curves", {}).update({k: v for k, v in frag.items() if "points" in v})
        open(path, "w", encoding="utf-8", newline="\n").write(json.dumps(spec, indent=2, ensure_ascii=False) + "\n")
    print(json.dumps(frag, indent=2, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    sys.exit(main())
