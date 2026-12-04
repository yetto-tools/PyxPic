"""Pinout completo de un chip o placa: todas las patas con su pastilla de color por tipo, sus funciones al lado, leyenda, notas, advertencias y fuentes."""
import os
import textwrap

from . import placas
from .hoja import C_FLASH, C_GPIO, C_ESP, C_GND, C_NC, C_RESET, C_VDD, COLOR_TIPO, MUTE, TXT, Hoja

LEYENDA = [("power", "alimentación"), ("gnd", "tierra"), ("reset", "reset / MCLR"), ("gpio", "E/S"), ("especial", "analógico / especial"), ("flash", "flash interna: no usar"), ("nc", "reservado")]


def _funciones(p, ancho=64):
    f = " · ".join(p["funciones"][:7])
    return f if len(f) <= ancho else f[: ancho - 1] + "…"


def pinout(d, salida):
    """Escribe el SVG del pinout de d en la carpeta salida y devuelve la ruta."""
    ancho_texto = 390
    probe = Hoja(10, 10, "", "")
    g = placas.dibujar(probe, d, 0, 0, completo=True)  # solo para conocer la geometria
    ancho = int(ancho_texto * 2 + (g["der"] - g["izq"]) + 60)
    ancho = max(ancho, 980)
    cx = ancho / 2
    top = 150
    verificado = "datos verificados con fuentes oficiales" if d["verificado"] == "completo" else "datos PARCIALMENTE verificados: ver notas"
    lineas = []
    for titulo, items, marca in (("Notas", d.get("notas", []), "• "), ("Advertencias", d.get("advertencias", []), "⚠ "), ("Fuentes", d.get("fuentes", []), "· ")):
        if not items:
            continue
        lineas.append((titulo, None))
        for it in items:
            env = textwrap.wrap(it, 150) or [""]
            lineas += [("", (marca if i == 0 else "   ") + t, titulo == "Advertencias") for i, t in enumerate(env)]
    alto_texto = 22 * len(lineas) + 20
    alto = top + (g["bottom"] - g["top"]) + 40 + alto_texto + 30
    h = Hoja(ancho, alto, f"Pinout {d['nombre']}", f"Patillaje de {d['nombre']} ({d.get('paquete', '')}) con el tipo y las funciones de cada pata")
    h.txt(24, 36, f"{d['nombre']} — pinout", 22, "#0f172a", "start", "bold")
    h.txt(24, 60, f"{d.get('paquete', '')} · alimentación {d.get('alimentacion', '?')} · lógica {d.get('logica', '?')}" + (" · NO tolera 5 V" if d.get("tolerante_5v") is False else ""), 13.5, MUTE)
    h.txt(24, 80, f"Vista desde arriba. {verificado}.", 12, MUTE)
    # leyenda
    x = 24
    for tipo, texto in LEYENDA:
        h.rect(x, 96, 18, 14, COLOR_TIPO[tipo], "none", 0, 7)
        h.txt(x + 24, 108, texto, 11.5, TXT)
        x += 24 + 7 * len(texto) + 18
    h.rect(12, top - 22, ancho - 24, (g["bottom"] - g["top"]) + 44, "#ffffff", "#cbd5e1", 1, 8)
    g = placas.dibujar(h, d, cx, top, completo=True)
    for p in d["pines"]:
        if not p["funciones"]:
            continue
        lado = placas.D.posicion(d, p)[0]
        y = g["y"][p["n"]]
        if lado == "izq":
            h.txt(g["izq"] - 8, y + 4, _funciones(p), 11.5, MUTE, "end")
        else:
            h.txt(g["der"] + 8, y + 4, _funciones(p), 11.5, MUTE, "start")
        if p.get("entrada") and p["tipo"] == "gpio":
            pass
    y = top + (g["bottom"] - g["top"]) + 56
    for item in lineas:
        if item[1] is None:
            y += 6
            h.txt(24, y, item[0], 14, "#0f172a", "start", "bold")
        else:
            h.txt(24, y, item[1], 12.5, "#b91c1c" if item[2] else TXT)
        y += 22
    os.makedirs(salida, exist_ok=True)
    ruta = os.path.join(salida, f"pinout-{d['id']}.svg")
    with open(ruta, "w", encoding="utf-8", newline="\n") as f:
        f.write(h.svg())
    return ruta
