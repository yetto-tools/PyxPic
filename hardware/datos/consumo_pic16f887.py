"""Genera las curvas de consumo (IDD e IPD) de devices/pic16f887/electrical.json desde las tablas y gráficas del DS40001291H.

Las tablas (17.2 a 17.4, páginas 242 a 244) son datos documentados: sufijo `.table`. Las gráficas del capítulo 18 (páginas 271 a 283) se leyeron a ojo (±0,05 mA o ±5 %):
son **estimadas**, sufijo `.graph`. Las claves son `idd.<modo>.<typ|max>.v<2p0>.<graph|table>` (x en MHz, y en la unidad que dice `y`) e `ipd.<base|módulo>.<typ|max85|max125>.table`
(x en V). Se ejecuta una vez; el JSON es la fuente de verdad.
"""
import collections, json, os
RAIZ = os.path.join(os.path.dirname(__file__), "..", "..")
P = os.path.join(RAIZ, "devices", "pic16f887", "electrical.json")
DOC = "DS40001291H"
j = json.loads(open(P, encoding="utf-8").read(), object_pairs_hook=collections.OrderedDict)
curves = collections.OrderedDict()


def vk(v):
    return "v" + str(v).replace(".", "p")


def add(key, x, y, pts, page, table, cond):
    curves[key] = collections.OrderedDict(x=x, y=y, points=[list(p) for p in pts], conditions=cond, cite=collections.OrderedDict(doc=DOC, page=page, table=table))


G = "leída de la gráfica a ojo (±0,05 mA o ±5 %): estimada. Típico = media estadística a 25 °C; máximo = media del peor caso de temperatura + 3σ (-40 a 125 °C)"
# EC (Figura 18-1 y 18-2), x en MHz, y en mA
ec_typ = {2.0: [(1, .08), (2, .15), (4, .28), (16, .91), (20, 1.12)], 3.0: [(1, .16), (2, .26), (4, .48), (16, 1.47), (20, 1.75)], 4.0: [(1, .22), (2, .37), (4, .68), (16, 2.07), (20, 2.48)],
          5.0: [(1, .27), (2, .47), (4, .85), (16, 2.61), (20, 3.10)], 5.5: [(1, .31), (2, .52), (4, .97), (16, 2.92), (20, 3.46)]}
ec_max = {2.0: [(1, .17), (2, .25), (4, .45), (16, 1.20), (20, 1.40)], 3.0: [(1, .25), (2, .40), (4, .72), (16, 2.13), (20, 2.52)], 4.0: [(1, .35), (2, .52), (4, .98), (16, 3.05), (20, 3.55)],
          5.0: [(1, .42), (2, .70), (4, 1.30), (16, 4.02), (20, 4.65)], 5.5: [(1, .45), (2, .78), (4, 1.45), (16, 4.55), (20, 5.20)]}
for v, p in ec_typ.items():
    add(f"idd.ec.typ.{vk(v)}.graph", "MHz", "mA", p, 271, "Figure 18-1 Typical IDD vs. FOSC over VDD (EC mode)", G)
for v, p in ec_max.items():
    add(f"idd.ec.max.{vk(v)}.graph", "MHz", "mA", p, 271, "Figure 18-2 Maximum IDD vs. FOSC over VDD (EC mode)", G)
# HS (Figuras 18-3 y 18-4)
hs_typ = {3.0: [(4, .58), (10, 1.16)], 3.5: [(4, .70), (10, 1.42)], 4.0: [(4, .82), (10, 1.68)], 4.5: [(4, .98), (10, 2.02), (20, 3.75)], 5.0: [(4, 1.05), (10, 2.15), (20, 3.98)], 5.5: [(4, 1.12), (10, 2.30), (20, 4.27)]}
hs_max = {3.0: [(4, .90), (10, 1.62)], 3.5: [(4, 1.07), (10, 1.95)], 4.0: [(4, 1.27), (10, 2.33)], 4.5: [(4, 1.50), (10, 2.75), (20, 4.70)], 5.0: [(4, 1.50), (10, 2.80), (20, 4.80)], 5.5: [(4, 1.50), (10, 2.85), (20, 4.90)]}
for v, p in hs_typ.items():
    add(f"idd.hs.typ.{vk(v)}.graph", "MHz", "mA", p, 272, "Figure 18-3 Typical IDD vs. FOSC over VDD (HS mode)", G)
for v, p in hs_max.items():
    add(f"idd.hs.max.{vk(v)}.graph", "MHz", "mA", p, 272, "Figure 18-4 Maximum IDD vs. FOSC over VDD (HS mode)", G)
# HFINTOSC (Figuras 18-11 y 18-12), x en MHz, y en µA
f_hf = [0.125, 0.25, 0.5, 1, 2, 4, 8]
hf_typ = {2.0: [190, 195, 210, 240, 300, 420, 650], 3.0: [295, 300, 320, 370, 455, 640, 1020], 4.0: [390, 400, 430, 490, 620, 880, 1430], 5.0: [480, 500, 540, 620, 790, 1130, 1860], 5.5: [540, 570, 620, 720, 900, 1270, 2100]}
hf_max = {2.0: [270, 270, 290, 335, 395, 520, 900], 3.0: [475, 450, 475, 530, 630, 830, 1270], 4.0: [600, 600, 630, 690, 820, 1100, 1710], 5.0: [920, 930, 980, 1060, 1230, 1580, 2290], 5.5: [1070, 1070, 1100, 1220, 1400, 1850, 2790]}
for v, y in hf_typ.items():
    add(f"idd.hfintosc.typ.{vk(v)}.graph", "MHz", "µA", list(zip(f_hf, y)), 276, "Figure 18-11 Typical IDD vs. FOSC over VDD (HFINTOSC mode)", G.replace("mA", "µA").replace("0,05 µA o ", ""))
for v, y in hf_max.items():
    add(f"idd.hfintosc.max.{vk(v)}.graph", "MHz", "µA", list(zip(f_hf, y)), 276, "Figure 18-12 Maximum IDD vs. FOSC over VDD (HFINTOSC mode)", G.replace("mA", "µA").replace("0,05 µA o ", ""))
# Tablas D010 a D019 (página 242): documentadas. (modo, tabla, x MHz, [(vdd, typ µA, max µA)])
T = "17.2 DC Characteristics D01x Supply Current (IDD)"
cond = "tabla del fabricante: típico a 25 °C, máximo en todo el rango de temperatura; pines de E/S en alta impedancia a VDD, MCLR a VDD, WDT apagado"
tabs = [("lp", 0.032, [(2, 13, 19), (3, 22, 30), (5, 33, 60)], "D010 LP, FOSC = 32 kHz"), ("xt", 1, [(2, 180, 250), (3, 290, 400), (5, 490, 650)], "D011 XT, FOSC = 1 MHz"),
        ("xt", 4, [(2, 280, 380), (3, 480, 670), (5, 900, 1400)], "D012 XT, FOSC = 4 MHz"), ("ec", 1, [(2, 170, 295), (3, 280, 480), (5, 470, 690)], "D013 EC, FOSC = 1 MHz"),
        ("ec", 4, [(2, 290, 450), (3, 490, 720), (5, 850, 1300)], "D014 EC, FOSC = 4 MHz"), ("lfintosc", 0.031, [(2, 8, 20), (3, 16, 40), (5, 31, 65)], "D015 LFINTOSC, FOSC = 31 kHz"),
        ("hfintosc", 4, [(2, 416, 520), (3, 640, 840), (5, 1130, 1600)], "D016 HFINTOSC, FOSC = 4 MHz"), ("hfintosc", 8, [(2, 650, 900), (3, 1010, 1300), (5, 1860, 2300)], "D017 HFINTOSC, FOSC = 8 MHz"),
        ("extrc", 4, [(2, 340, 580), (3, 550, 900), (5, 920, 1400)], "D018 EXTRC, FOSC = 4 MHz (sin la corriente de REXT)"), ("hs", 20, [(4.5, 3800, 4700), (5, 4000, 4800)], "D019 HS, FOSC = 20 MHz")]
acc = collections.OrderedDict()
for mode, f, rows, d in tabs:
    for vdd, typ, mx in rows:
        for case, val in (("typ", typ), ("max", mx)):
            acc.setdefault((mode, case, vdd), []).append((f, val))
params = collections.OrderedDict()
single = collections.defaultdict(dict)
for (mode, case, vdd), pts in acc.items():
    if len(pts) >= 2:
        add(f"idd.{mode}.{case}.{vk(float(vdd))}.table", "MHz", "µA", sorted(pts), 242, T, cond)
    else:
        single[(mode, pts[0][0], vdd)][case] = pts[0][1]
for (mode, f, vdd), d in single.items():
    ftag = f"f{int(round(f * 1000))}khz" if f < 1 else f"f{int(f)}mhz"
    params[f"idd.{mode}.{ftag}.{vk(float(vdd))}"] = collections.OrderedDict(unit="µA", typ=d["typ"], max=d["max"], conditions=f"{mode.upper()} a {f} MHz y VDD = {vdd} V; {cond}", cite=collections.OrderedDict(doc=DOC, page=242, table=T))
# IPD (páginas 243 y 244). x = VDD en V, y en µA
TP = "17.3 DC Characteristics D02x Power-down Current (IPD)"
TE = "17.4 DC Characteristics D02xE Power-down Current (IPD), extendido"
cn = "tabla del fabricante: típico a 25 °C a 5,0 V salvo que se diga; máximo industrial (-40 a +85 °C) o extendido (-40 a +125 °C); el valor del módulo se SUMA al IPD base (nota 1 de la tabla)"
ipd = {
    "base": {"typ": [(2, .05), (3, .15), (5, .35)], "max85": [(2, 1.2), (3, 1.5), (5, 1.8)], "max125": [(2, 9), (3, 11), (5, 15)]},
    "wdt": {"typ": [(2, 1.0), (3, 2.0), (5, 3.0)], "max85": [(2, 2.2), (3, 4.0), (5, 7.0)], "max125": [(2, 28), (3, 30), (5, 35)]},
    "bor": {"typ": [(3, 42), (5, 85)], "max85": [(3, 60), (5, 122)], "max125": [(3, 65), (5, 127)]},
    "comp": {"typ": [(2, 32), (3, 60), (5, 120)], "max85": [(2, 45), (3, 78), (5, 160)], "max125": [(2, 45), (3, 78), (5, 160)]},
    "cvref_hi": {"typ": [(2, 30), (3, 45), (5, 75)], "max85": [(2, 36), (3, 55), (5, 95)], "max125": [(2, 70), (3, 90), (5, 120)]},
    "cvref_lo": {"typ": [(2, 39), (3, 59), (5, 98)], "max85": [(2, 47), (3, 72), (5, 124)], "max125": [(2, 91), (3, 117), (5, 156)]},
    "t1osc": {"typ": [(2, 2.0), (3, 2.5), (5, 3.0)], "max85": [(2, 5.0), (3, 5.5), (5, 7.0)], "max125": [(2, 18), (3, 21), (5, 24)]},
    "adc": {"typ": [(3, .30), (5, .36)], "max85": [(3, 1.6), (5, 1.9)], "max125": [(3, 12), (5, 16)]},
    "vp6": {"typ": [(3, 90), (5, 125)], "max85": [(3, 125), (5, 162)], "max125": [(3, 130), (5, 170)]},
}
names = {"base": "D020 base (WDT, BOR, comparadores, VREF y T1OSC apagados)", "wdt": "D021 WDT", "bor": "D022 BOR (con VDD ≥ 3 V)", "comp": "D023 los dos comparadores", "cvref_hi": "D024 CVREF rango alto",
         "cvref_lo": "D025 CVREF rango bajo", "t1osc": "D026 oscilador de T1 a 32,768 kHz", "adc": "D027 ADC sin conversión en curso", "vp6": "D028 referencia VP6"}
for mod, d in ipd.items():
    for case, pts in d.items():
        add(f"ipd.{mod}.{case}.table", "V", "µA", pts, 244 if case == "max125" else 243, TE if case == "max125" else TP, f"{names[mod]}; {cn}")
j["curves"] = curves
for k in [k for k in j["params"] if k.startswith("idd.")]:
    del j["params"][k]
j["params"].update(params)
open(P, "w", encoding="utf-8").write(json.dumps(j, ensure_ascii=False, indent=2) + "\n")
print(len(curves), "curvas")
