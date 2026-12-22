#!/usr/bin/env python3
"""Convierte un archivo de resultados de calibración en los parámetros de devices/<chip>/electrical.json.

Uso:  python hardware/calibracion/aplicar.py hardware/calibracion/C20-lfintosc-arranque/resultados/PIC16F887-2026-12-20.json

No modifica nada: imprime el fragmento JSON para pegarlo (o `--write devices/pic16f887/electrical.json` para añadirlo). Cada valor lleva una cita a la MEDIDA
(doc = «MEDIDA <prueba> <chip> <fecha>», página 1, y en `table` cuántas capturas y a qué tensión y temperatura): no se inventa una página de datasheet.
"""
import json, statistics, sys

TCY_LF_US = 4e6 / 31000.0  # ciclo de instrucción a 31 kHz


def cite(r, what):
    if r.get("origin") == "synthetic":
        return {"doc": f"SINTÉTICO {r['test']} (no es una medida)", "page": 1, "table": what}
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
    """Curvas de VOH y VOL **por VDD** y con unidades explícitas: la corriente en A (eje `A`), la tensión del pin en V (VOL, eje `V`) o la caída desde VDD en V (VOH, eje `V_below_VDD`).

    Las repeticiones de un mismo punto (mismo nivel, VDD y resistencia) se agregan con la mediana antes de interpolar. Cada serie lleva su VDD en el nombre
    (`dc.vol_vs_iol@5.00V`): no se mezclan tensiones de alimentación en una curva."""
    groups = {}
    for p in r["points"]:
        if p["level"] not in ("high", "low"):
            raise SystemExit(f"nivel desconocido {p['level']!r}")
        for k in ("vdd", "v_pin", "r_ohm"):
            if not isinstance(p.get(k), (int, float)) or isinstance(p.get(k), bool) or p[k] != p[k] or abs(p[k]) == float("inf"):
                raise SystemExit(f"punto con `{k}` ausente o no finito: {p}")
        if p["r_ohm"] <= 0:
            raise SystemExit(f"resistencia no positiva: {p}")
        groups.setdefault((p["level"], round(p["vdd"], 2)), {}).setdefault(p["r_ohm"], []).append(p)
    out = {}
    for (level, vdd), by_r in sorted(groups.items()):
        pts = []
        for r_ohm, reps in by_r.items():
            v = statistics.median(q["v_pin"] for q in reps)
            vd = statistics.median(q["vdd"] for q in reps)
            if level == "high":
                pts.append((v / r_ohm, vd - v))  # entrega v/R a una carga a masa; la caída es VDD − v
            else:
                pts.append((((vd - v) / r_ohm), v))  # absorbe (VDD − v)/R de una carga a VDD
        pts.sort()
        pts = [[float(f"{i:.9g}"), float(f"{d:.6g}")] for i, d in pts]
        for a, b in zip(pts, pts[1:]):
            if a[0] == b[0]:
                raise SystemExit(f"dos corrientes iguales tras redondear en {level} a {vdd} V: {a}, {b}")
        if len(pts) < 2 or any(i <= 0 for i, _ in pts):
            continue
        name = ("dc.voh_vs_ioh" if level == "high" else "dc.vol_vs_iol") + f"@{vdd:.2f}V"
        out[name] = {"x": "A", "y": "V_below_VDD" if level == "high" else "V", "points": pts,
                     "conditions": f"VDD = {vdd:.2f} V en el encapsulado, {r.get('temp_c', '?')} °C, {len(by_r)} cargas, mediana de las repeticiones",
                     "cite": cite(r, f"{sum(len(v) for v in by_r.values())} capturas a {vdd:.2f} V")}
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
    if r.get("test") == "C23":
        # los datos reservados para validar no pueden ajustar el modelo, y lo sintético ni es una medida ni entra al catálogo
        if r.get("role") != "calibration":
            print(f"role = {r.get('role')!r}: solo un archivo con role \"calibration\" puede generar parámetros (los de validación se reservan para evaluar el modelo)")
            return 1
        if r.get("origin") not in ("physical", "synthetic"):
            print("falta `origin` (\"physical\" o \"synthetic\")")
            return 1
        if r.get("device") != "PIC16F887":
            print(f"device = {r.get('device')!r}: este catálogo es del PIC16F887")
            return 1
        if r["origin"] == "synthetic" and "--write" in sys.argv:
            print("origin = synthetic: un dato sintético no se escribe en el catálogo del dispositivo")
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
