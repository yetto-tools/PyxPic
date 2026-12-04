"""Dibujo de chips DIP y de placas (Pico, ESP32-DevKitC, NodeMCU) vistos desde arriba, con una pastilla de color en cada pata usada.

Las placas se dibujan con sus componentes reales (como en los renders de Wokwi): USB, botones, chip USB-serie, regulador, modulo Wi-Fi con su QR
y su antena, agujeros de montaje y las etiquetas serigrafiadas junto a cada pad. Las tres con el USB arriba."""
from . import datos as D
from .hoja import COLOR_TIPO, MONO, pastilla

PITCH = 22


def _geom_dip(d):
    return len(d["pines"]) // 2


def dibujar_dip(h, d, cx, top, usados=None, completo=False, ancho_pastilla=82):
    """DIP visto desde arriba: cuerpo negro, muesca arriba, punto amarillo en el pin 1, patillas plateadas.
    usados: {n: (color, texto)} pastillas a dibujar. completo=True pone una pastilla de color por tipo en TODAS las patas.
    Devuelve {"y": {n: y}, "izq": x exterior izquierdo de las pastillas, "der": ..., "x0", "x1", "top", "bottom"}."""
    filas = _geom_dip(d)
    ancho = 120
    alto = filas * PITCH + 16
    x0 = cx - ancho / 2
    h.rect(x0, top, ancho, alto, "#111827", "#000", 1.5, 5)
    h.add(f'<path d="M{cx-9},{top} a9,9 0 0 0 18,0" fill="#4b5563"/>')
    h.circ(x0 + 12, top + 14, 3.2, "#facc15")
    h.txt(cx, top + alto / 2 + 5, d["nombre"].replace("PIC16", "16").replace("PICAXE-", ""), 16 if filas > 4 else 13, "#f8fafc", "middle", "bold", MONO)
    ys = {}
    pills = dict(usados or {})
    if completo:
        for p in d["pines"]:
            pills.setdefault(p["n"], (COLOR_TIPO[p["tipo"]], f"{p['n']} {p['nombre']}"))
    for p in d["pines"]:
        lado, fila = D.posicion(d, p)
        y = top + 8 + PITCH / 2 + fila * PITCH
        ys[p["n"]] = y
        izq = lado == "izq"
        h.rect(x0 - 10 if izq else x0 + ancho, y - 4, 10, 8, "url(#metal)", "#6b7280", 0.8, 1.5)
        if p["n"] not in pills:
            h.txt(x0 + (6 if izq else ancho - 6), y + 3.5, str(p["n"]), 9, "#94a3b8", "start" if izq else "end", "normal", MONO)
    for n, (color, texto) in pills.items():
        lado, _ = D.posicion(d, D.pin(d, n))
        borde = (x0 - 14) if lado == "izq" else (x0 + ancho + 14)
        pastilla(h, borde, ys[n], ancho_pastilla, color, texto, -1 if lado == "izq" else 1)
    return {"y": ys, "izq": x0 - 14 - ancho_pastilla, "der": x0 + ancho + 14 + ancho_pastilla, "x0": x0, "x1": x0 + ancho, "top": top, "bottom": top + alto}


# ---------------------------------------------------------------------------------------------- piezas de placa
ESTILOS = {
    "pico": dict(pcb="#1f8a4c", borde="#14532d", ancho=170, pad_top=60, pad_bot=60, silk="#f0fdf4", pad="oro"),
    "esp32-devkitc": dict(pcb="#111827", borde="#030712", ancho=236, pad_top=40, pad_bot=18, silk="#e5e7eb", pad="blanco"),
    "nodemcu": dict(pcb="#111827", borde="#030712", ancho=212, pad_top=40, pad_bot=38, silk="#e5e7eb", pad="blanco"),
    "nano": dict(pcb="#0e7490", borde="#164e63", ancho=168, pad_top=62, pad_bot=64, silk="#ecfeff", pad="oro"),
    "uno-r4": dict(pcb="#0e7c86", borde="#134e4a", ancho=340, pad_top=84, pad_bot=70, silk="#ecfeff", pad="negro"),
}
ORO, PLATA, PLATA_OSC = "#d6b25e", "#d1d5db", "#9ca3af"


def _usb_micro(h, cx, y, ancho=56):
    """Conector micro-USB metalico que sobresale por el borde superior; y es el borde."""
    h.rect(cx - ancho / 2, y - 9, ancho, 32, "url(#metal)", "#6b7280", 1.2, 3)
    h.rect(cx - ancho / 2 + 7, y + 4, ancho - 14, 14, "#0b1120", "#374151", 1, 2)
    h.txt(cx, y + 36, "USB", 8, "#cbd5e1", "middle")


def _boton(h, x, y, etq=None, silk="#e5e7eb"):
    """Pulsador SMD plateado con su boton redondo."""
    h.rect(x - 13, y - 10, 26, 20, PLATA, "#6b7280", 1, 3)
    h.circ(x, y, 6.5, "#374151", "#111827", 1)
    h.circ(x, y, 3, "#9ca3af")
    if etq:
        h.txt(x, y + 24, etq, 7.5, silk, "middle")


def _ic(h, x, y, w, alto, texto="", punto=True, ticks=True):
    """Circuito integrado negro con marcas de patas y punto de pin 1."""
    h.rect(x, y, w, alto, "#0b1120", "#334155", 1, 2)
    if ticks:
        for i in range(1, 6):
            for px, py, lw, lh in ((x - 3, y + i * alto / 6, 3, 2), (x + w, y + i * alto / 6, 3, 2)):
                h.rect(px, py - 1, lw, lh, PLATA_OSC, "none", 0, 0.5)
            for px, py, lw, lh in ((x + i * w / 6 - 1, y - 3, 2, 3), (x + i * w / 6 - 1, y + alto, 2, 3)):
                h.rect(px, py, lw, lh, PLATA_OSC, "none", 0, 0.5)
    if punto:
        h.circ(x + 5, y + 5, 1.6, "#94a3b8")
    if texto:
        h.txt(x + w / 2, y + alto / 2 + 3, texto, 7, "#94a3b8", "middle")


def _smd(h, x, y, w=8, alto=4, color="#9ca3af"):
    h.rect(x, y, w, alto, color, "#4b5563", 0.5, 0.8)


def _qr(h, x, y, lado=40):
    """Un QR de adorno (patron fijo): cuadro blanco con los tres localizadores y modulos negros."""
    h.rect(x, y, lado, lado, "#fff", "#9ca3af", 0.8, 1)
    m = lado / 11
    for ox, oy in ((1, 1), (6, 1), (1, 6)):
        h.rect(x + ox * m, y + oy * m, 4 * m, 4 * m, "#111", "none", 0, 0)
        h.rect(x + (ox + 1) * m, y + (oy + 1) * m, 2 * m, 2 * m, "#fff", "none", 0, 0)
    patron = [(6, 6), (8, 6), (9, 7), (7, 8), (6, 9), (9, 9), (8, 10), (10, 8), (7, 6), (10, 10), (6, 7)]
    for ox, oy in patron:
        h.rect(x + ox * m, y + oy * m, m, m, "#111", "none", 0, 0)


def _antena(h, x, y, w, alto, fondo):
    """Zona de antena: PCB sin cobre con la pista en meandro."""
    h.rect(x, y, w, alto, fondo, "#052e16", 1, 2)
    pts, n = [], 7
    paso = (w - 16) / n
    for i in range(n):
        xa = x + 8 + i * paso
        pts += [(xa, y + alto - 8), (xa, y + 8), (xa + paso / 2, y + 8), (xa + paso / 2, y + alto - 8)]
    h.add('<polyline points="' + " ".join(f"{a:.1f},{b:.1f}" for a, b in pts) + f'" fill="none" stroke="{ORO}" stroke-width="2.2" stroke-linejoin="round"/>')


def _agujero(h, x, y, pcb):
    h.circ(x, y, 9, "#f8fafc", "#cbd5e1", 1)
    h.circ(x, y, 5.5, pcb)


def _arte_pico(h, d, est, cx, top, alto, x0, x1):
    pcb, silk = est["pcb"], est["silk"]
    _usb_micro(h, cx, top)
    h.rect(x0 + 44, top + 14, 11, 8, "#bbf7d0", "#14532d", 0.8, 1)
    h.txt(x0 + 38, top + 34, "LED", 7.5, silk, "middle")
    h.circ(x0 + 52, top + 52, 9, "#f8fafc", "#9ca3af", 1.2)
    h.circ(x0 + 52, top + 52, 5, "#d1d5db")
    h.txt(x0 + 52, top + 74, "BOOTSEL", 7, silk, "middle")
    _ic(h, cx - 22, top + 118, 44, 44, "RP2040")
    h.circ(cx - 14, top + 126, 2, "#e5e7eb")
    _ic(h, cx - 48, top + 190, 22, 14, "", False, False)
    h.rect(cx + 24, top + 184, 12, 22, PLATA, "#6b7280", 0.8, 1)
    for i in range(4):
        _smd(h, cx - 34 + i * 12, top + 220, 7, 4)
    h.add(f'<text x="{cx-38}" y="{top+alto/2+30}" font-size="9.5" fill="{silk}" text-anchor="middle" font-weight="bold" font-family="Segoe UI, Arial, sans-serif" transform="rotate(-90 {cx-38} {top+alto/2+30})">Raspberry Pi Pico © 2020</text>')
    for i, (dx, dy) in enumerate(((0, 0), (-9, 8), (9, 8), (-4, 17), (5, 17))):
        h.circ(cx + 14 + dx, top + alto - 78 + dy, 4.6, "none", silk, 1.2)
    h.txt(cx, top + alto - 24, "DEBUG", 7.5, silk, "middle")
    for i in range(3):
        h.circ(cx - 14 + i * 14, top + alto - 12, 3.4, "url(#oro)")


def _arte_esp32(h, d, est, cx, top, alto, x0, x1):
    pcb, silk = est["pcb"], est["silk"]
    _usb_micro(h, cx, top, 60)
    _boton(h, cx - 62, top + 34, "BOOT", silk)
    _boton(h, cx + 62, top + 34, "EN", silk)
    _ic(h, cx - 20, top + 100, 40, 40, "CP2102")
    for i in range(3):
        _smd(h, cx - 52, top + 112 + i * 9, 10, 5)
        _smd(h, cx + 42, top + 112 + i * 9, 10, 5)
    h.rect(cx - 18, top + 160, 36, 24, "#0b1120", "#334155", 1, 2)
    h.rect(cx - 8, top + 184, 16, 10, PLATA_OSC, "#6b7280", 0.8, 1)
    h.txt(cx, top + 176, "3V3", 6.5, "#94a3b8", "middle")
    _smd(h, cx + 30, top + 164, 7, 14, "#d97706")
    my = top + alto - 196
    h.rect(cx - 66, my, 132, 128, "url(#metal)", "#6b7280", 1.2, 3)
    _qr(h, cx - 56, my + 10, 40)
    h.txt(cx + 22, my + 28, "ESP32", 12, "#1f2937", "middle", "bold")
    h.txt(cx + 22, my + 42, "WROOM-32", 8.5, "#374151", "middle")
    h.txt(cx, my + 88, "ESPRESSIF", 13, "#374151", "middle", "bold")
    h.txt(cx, my + 108, "2.4 GHz Wi-Fi + BT", 7.5, "#4b5563", "middle")
    _antena(h, cx - 66, my + 128, 132, alto - (my - top) - 128 - 8, "#0b3d2e")


def _arte_nodemcu(h, d, est, cx, top, alto, x0, x1):
    pcb, silk = est["pcb"], est["silk"]
    for ax, ay in ((x0 + 17, top + 17), (x1 - 17, top + 17), (x0 + 17, top + alto - 17), (x1 - 17, top + alto - 17)):
        _agujero(h, ax, ay, pcb)
    _usb_micro(h, cx, top, 56)
    _boton(h, cx - 56, top + 36, "FLASH", silk)
    _boton(h, cx + 56, top + 36, "RST", silk)
    _ic(h, cx - 20, top + 96, 40, 40, "CP2102")
    for i in range(4):
        _smd(h, cx - 60, top + 104 + i * 8, 9, 4)
        _smd(h, cx + 51, top + 104 + i * 8, 9, 4)
    h.rect(cx - 22, top + 158, 44, 26, "#0b1120", "#334155", 1, 2)
    h.rect(cx - 10, top + 184, 20, 9, PLATA_OSC, "#6b7280", 0.8, 1)
    _smd(h, cx + 32, top + 160, 16, 24, "#d97706")
    my = top + alto - 218
    h.rect(cx - 50, my, 100, 110, "url(#metal)", "#6b7280", 1.2, 3)
    h.txt(cx, my + 40, "ISM 2.4GHz", 8.5, "#374151", "middle", "bold")
    h.txt(cx, my + 54, "PA +25dBm", 7.5, "#4b5563", "middle")
    h.txt(cx, my + 68, "802.11b/g/n", 8.5, "#374151", "middle", "bold")
    h.txt(cx, my + 98, "ESP-12E", 9, "#1f2937", "middle", "bold")
    _antena(h, cx - 50, my + 110, 100, alto - (my - top) - 110 - 24, "#1e3a8a")


def _logo_arduino(h, cx, y, silk="#f8fafc"):
    """El simbolo del infinito de Arduino: dos aros con «−» y «+»."""
    h.circ(cx - 15, y, 13, "none", silk, 3.2)
    h.circ(cx + 15, y, 13, "none", silk, 3.2)
    h.txt(cx - 15, y + 5, "−", 15, silk, "middle", "bold")
    h.txt(cx + 15, y + 5, "+", 15, silk, "middle", "bold")


def _icsp(h, x, y, etq="ICSP"):
    """Cabecera ICSP de 2x3: carcasa negra y seis pines dorados."""
    h.rect(x, y, 36, 24, "#0b1120", "#334155", 1, 2)
    for i in range(3):
        for j in range(2):
            h.circ(x + 8 + i * 10, y + 7 + j * 10, 2.6, "url(#oro)")
    h.txt(x + 18, y + 38, etq, 7.5, "#e5e7eb", "middle")


def _led_smd(h, x, y, color, etq):
    h.rect(x - 4, y - 2.5, 8, 5, color, "#0f172a", 0.6, 1)
    h.txt(x + 9, y + 3, etq, 6.5, "#e5e7eb", "start")


def _arte_nano(h, d, est, cx, top, alto, x0, x1):
    silk = est["silk"]
    h.rect(cx - 21, top - 11, 42, 32, "url(#metal)", "#6b7280", 1.2, 3)
    h.rect(cx - 15, top + 1, 30, 9, "#0b1120", "#374151", 1, 2)
    h.txt(cx, top + 34, "mini-USB", 7, silk, "middle")
    _ic(h, cx - 20, top + 48, 40, 16, "FT232RL", False, True)
    _led_smd(h, cx - 30, top + 92, "#ef4444", "TX")
    _led_smd(h, cx - 30, top + 104, "#22c55e", "RX")
    _led_smd(h, cx + 12, top + 92, "#f59e0b", "L")
    _led_smd(h, cx + 12, top + 104, "#22c55e", "ON")
    _ic(h, cx - 20, top + 124, 40, 40, "ATmega328P")
    h.rect(cx + 26, top + 176, 18, 8, PLATA, "#6b7280", 0.8, 1.5)
    _boton(h, cx, top + 206, None)
    h.txt(cx, top + 232, "RESET", 7, silk, "middle")
    h.add(f'<text x="{cx}" y="{top+292}" font-size="13" fill="{silk}" text-anchor="middle" font-weight="bold" font-family="Segoe UI, Arial, sans-serif" letter-spacing="1">NANO</text>')
    h.txt(cx, top + 306, "ARDUINO", 7.5, silk, "middle")
    _icsp(h, cx - 18, alto - 52)


def _arte_uno_r4(h, d, est, cx, top, alto, x0, x1):
    silk = est["silk"]
    for ax, ay in ((x0 + 40, top + 62), (x1 - 104, top + 66), (x0 + 60, top + alto - 24), (x1 - 60, top + alto - 24)):
        _agujero(h, ax, ay, est["pcb"])
    h.rect(x0 + 50, top - 14, 58, 76, "#0b1120", "#334155", 1.5, 4)
    h.circ(x0 + 79, top + 14, 11, "#111827", "#475569", 1.2)
    h.txt(x0 + 79, top + 48, "DC 6-24 V", 7, "#94a3b8", "middle")
    h.rect(cx + 6, top - 10, 44, 32, "url(#metal)", "#6b7280", 1.2, 3)
    h.rect(cx + 12, top + 2, 32, 9, "#0b1120", "#374151", 1, 2)
    h.txt(cx + 28, top + 36, "USB-C", 7, silk, "middle")
    h.circ(x1 - 40, top + 38, 11, "#f8fafc", "#9ca3af", 1.2)
    h.circ(x1 - 40, top + 38, 6, "#d1d5db")
    h.txt(x1 - 40, top + 60, "RESET", 7, silk, "middle")
    _led_smd(h, x0 + 52, top + 96, "#22c55e", "ON")
    _led_smd(h, x0 + 52, top + 110, "#f59e0b", "L")
    _led_smd(h, x0 + 52, top + 124, "#ef4444", "TX")
    _led_smd(h, x0 + 52, top + 138, "#22c55e", "RX")
    _ic(h, cx - 32, top + 190, 64, 64, "R7FA4M1AB3CFM")
    h.circ(cx - 24, top + 198, 2, "#e5e7eb")
    h.txt(cx, top + 270, "RA4M1 · 48 MHz", 8, silk, "middle")
    h.rect(cx + 56, top + 200, 16, 8, PLATA, "#6b7280", 0.8, 1.5)
    for i in range(5):
        _smd(h, cx - 38 + i * 12, top + 282, 7, 4)
    _logo_arduino(h, cx, top + 340, silk)
    h.add(f'<text x="{cx}" y="{top+384}" font-size="14" fill="{silk}" text-anchor="middle" font-weight="bold" font-family="Segoe UI, Arial, sans-serif" letter-spacing="1">UNO R4</text>')
    h.txt(cx, top + 400, "MINIMA", 10, silk, "middle", "bold")
    _icsp(h, cx - 30, top + alto - 56)
    h.rect(x1 - 110, top + alto - 52, 44, 18, "#0b1120", "#334155", 1, 2)
    for i in range(5):
        h.circ(x1 - 102 + i * 8.5, top + alto - 43, 2.2, "url(#oro)")


ARTE = {"pico": _arte_pico, "esp32-devkitc": _arte_esp32, "nodemcu": _arte_nodemcu, "nano": _arte_nano, "uno-r4": _arte_uno_r4}


def dibujar_modulo(h, d, cx, top, usados=None, completo=False, ancho_pastilla=None):
    """Placa vista desde arriba con su PCB, componentes y una fila de pads con su nombre serigrafiado por lado. Misma devolucion que dibujar_dip."""
    estilo = d["dibujo"]["estilo"]
    est = ESTILOS[estilo]
    ancho_pastilla = ancho_pastilla or (96 if d.get("numerar") else 78)
    filas = max(p["fila"] for p in d["pines"]) + 1
    ancho = est["ancho"]
    x0, x1 = cx - ancho / 2, cx + ancho / 2
    alto = est["pad_top"] + filas * PITCH + est["pad_bot"]
    h.rect(x0, top, ancho, alto, est["pcb"], est["borde"], 2, 10)
    ARTE[estilo](h, d, est, cx, top, alto, x0, x1)
    ys = {}
    pills = dict(usados or {})
    if completo:
        for p in d["pines"]:
            pills.setdefault(p["n"], (COLOR_TIPO[p["tipo"]], f"{p['n']} {p['nombre']}" if d.get("numerar") else f"{p['nombre']}"))
    for p in d["pines"]:
        lado, fila = D.posicion(d, p)
        y = top + est["pad_top"] + PITCH / 2 + fila * PITCH
        ys[p["n"]] = y
        izq = lado == "izq"
        px = x0 + 11 if izq else x1 - 11
        if est["pad"] == "negro":
            # cabecera hembra de plastico negro (las Arduino UNO)
            h.rect(px - 9, y - 10, 18, 20, "#0b1120", "#334155", 0.8, 2)
            h.rect(px - 3.5, y - 3.5, 7, 7, "#64748b", "none", 0, 1)
        else:
            if est["pad"] == "oro":
                h.circ(px, y, 6.2, "url(#oro)", "#92400e", 0.8)
            else:
                h.circ(px, y, 6.2, "#f8fafc", "#cbd5e1", 0.8)
            h.circ(px, y, 2.4, est["pcb"])
        # nombre serigrafiado junto al pad (en el Pico, el numero de pata; en las demas, el nombre impreso en la placa)
        silk = str(p["n"]) if d.get("numerar") else p["nombre"]
        h.txt(px + (11 if izq else -11), y + 3.2, silk, 8.5, est["silk"], "start" if izq else "end", "bold", MONO)
    for n, (color, texto) in pills.items():
        lado, _ = D.posicion(d, D.pin(d, n))
        borde = (x0 - 4) if lado == "izq" else (x1 + 4)
        pastilla(h, borde, ys[n], ancho_pastilla, color, texto, -1 if lado == "izq" else 1)
    return {"y": ys, "izq": x0 - 4 - ancho_pastilla, "der": x1 + 4 + ancho_pastilla, "x0": x0, "x1": x1, "top": top, "bottom": top + alto}


def dibujar(h, d, cx, top, usados=None, completo=False):
    return (dibujar_modulo if d["tipo"] == "modulo" else dibujar_dip)(h, d, cx, top, usados, completo)
