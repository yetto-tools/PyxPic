#!/usr/bin/env python3
"""Genera los diagramas de las pruebas en hardware (hardware/diagramas/*.svg).

    python hardware/diagramas/generar.py

Los numeros y nombres de pin de PIC16F887, PIC16F876A y PIC16F628A salen de los Device Packs (devices/*/pins.json); los del PIC12F675
estan escritos a mano de la hoja de datos DS41190G p.4 (no hay pack). Solo usa la biblioteca estandar.
"""
import json
import math
import os
from html import escape

AQUI = os.path.dirname(os.path.abspath(__file__))
RAIZ = os.path.abspath(os.path.join(AQUI, "..", ".."))

PASO = [118]
INK, MUTED, WIRE, VDDC, SIG = "#1f2937", "#475569", "#111827", "#b91c1c", "#1d4ed8"
CHIP_FILL, PIECE_FILL, SCOPE_FILL, NOTE_FILL = "#eef2ff", "#f8fafc", "#fef3c7", "#f1f5f9"
FONT = "font-family=\"Segoe UI, Helvetica, Arial, sans-serif\""

# ----------------------------------------------------------------------------------------------- los cuatro PIC
def cargar_pines(dir_pack):
    j = json.load(open(os.path.join(RAIZ, "devices", dir_pack, "pins.json"), encoding="utf-8"))
    pk = j["packages"][0]
    return {p["number"]: (p["name"], p.get("functions", [])) for p in pk["pins"]}, pk["name"], pk["pin_count"]


def pic(clave, nombre, dir_pack=None, pines=None, paquete=None, total=None, **kw):
    if dir_pack:
        pines, paquete, total = cargar_pines(dir_pack)
    return dict(clave=clave, nombre=nombre, pines=pines, paquete=paquete, total=total, **kw)


PICS = {
    "887": pic("887", "PIC16F887", "pic16f887", vdd=11, vss=12, mclr=1, otros_vdd="32", otros_vss="31", reloj="INTOSC 4 MHz (interno)", fuente="DS40001291H p.7"),
    "876a": pic("876a", "PIC16F876A", "pic16f876a", vdd=20, vss=8, mclr=1, otros_vdd="", otros_vss="19", reloj="cristal de 4 MHz (no tiene oscilador interno)", fuente="DS39582C p.2"),
    "628a": pic("628a", "PIC16F628A", "pic16f628a", vdd=14, vss=5, mclr=4, otros_vdd="", otros_vss="", reloj="INTOSC 4 MHz (interno)", fuente="DS40044G p.4"),
    "675": pic(
        "675", "PIC12F675",
        pines={1: ("VDD", []), 2: ("GP5", ["T1CKI", "OSC1", "CLKIN"]), 3: ("GP4", ["AN3", "T1G", "OSC2", "CLKOUT"]), 4: ("GP3", ["MCLR", "VPP"]),
               5: ("GP2", ["AN2", "T0CKI", "INT", "COUT"]), 6: ("GP1", ["AN1", "CIN-", "VREF", "ICSPCLK"]), 7: ("GP0", ["AN0", "CIN+", "ICSPDAT"]), 8: ("VSS", [])},
        paquete="PDIP8", total=8, vdd=1, vss=8, mclr=4, otros_vdd="", otros_vss="", reloj="INTOSC 4 MHz (interno)", fuente="DS41190G p.4 (sin Device Pack)",
    ),
}


# ----------------------------------------------------------------------------------------------- SVG basico
class Lienzo:
    def __init__(self, ancho, alto, titulo, descr):
        self.w, self.h, self.titulo, self.descr = ancho, alto, titulo, descr
        self.o = []

    def add(self, s):
        self.o.append(s)

    def linea(self, x1, y1, x2, y2, color=WIRE, w=2, extra=""):
        self.add(f'<line x1="{x1:.1f}" y1="{y1:.1f}" x2="{x2:.1f}" y2="{y2:.1f}" stroke="{color}" stroke-width="{w}" stroke-linecap="round" {extra}/>')

    def poli(self, pts, color=WIRE, w=2, fill="none"):
        p = " ".join(f"{x:.1f},{y:.1f}" for x, y in pts)
        self.add(f'<polyline points="{p}" fill="{fill}" stroke="{color}" stroke-width="{w}" stroke-linejoin="round" stroke-linecap="round"/>')

    def rect(self, x, y, w, h, fill=PIECE_FILL, stroke=INK, sw=1.5, rx=4):
        self.add(f'<rect x="{x:.1f}" y="{y:.1f}" width="{w:.1f}" height="{h:.1f}" rx="{rx}" fill="{fill}" stroke="{stroke}" stroke-width="{sw}"/>')

    def circ(self, x, y, r=3.5, fill=WIRE, stroke=None):
        self.add(f'<circle cx="{x:.1f}" cy="{y:.1f}" r="{r}" fill="{fill}"' + (f' stroke="{stroke}" stroke-width="1.5"' if stroke else "") + "/>")

    def txt(self, x, y, s, tam=13, color=INK, ancla="middle", peso="normal", estilo=""):
        self.add(f'<text x="{x:.1f}" y="{y:.1f}" font-size="{tam}" fill="{color}" text-anchor="{ancla}" font-weight="{peso}" {estilo} {FONT}>{escape(s)}</text>')

    def grupo(self, x1, y1, x2, y2):
        """Abre un grupo con el eje x local a lo largo de (x1,y1)->(x2,y2). Devuelve la longitud."""
        L = math.hypot(x2 - x1, y2 - y1)
        ang = math.degrees(math.atan2(y2 - y1, x2 - x1))
        self.add(f'<g transform="translate({x1:.1f} {y1:.1f}) rotate({ang:.2f})" fill="none" stroke="{WIRE}" stroke-width="2" stroke-linejoin="round" stroke-linecap="round">')
        return L

    def fin(self):
        self.add("</g>")

    def svg(self):
        cab = (f'<?xml version="1.0" encoding="UTF-8"?>\n<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {self.w} {self.h}" width="{self.w}" height="{self.h}" role="img" aria-labelledby="t d">\n'
               f'<title id="t">{escape(self.titulo)}</title><desc id="d">{escape(self.descr)}</desc>\n<rect width="100%" height="100%" fill="#ffffff"/>\n')
        return cab + "\n".join(self.o) + "\n</svg>\n"


# ----------------------------------------------------------------------------------------------- simbolos (a lo largo de un segmento)
def resistor(c, x1, y1, x2, y2, etq="", lado=-1, alto=7):
    L = c.grupo(x1, y1, x2, y2)
    m, z = 14, (L - 28) / 6
    pts = [(0, 0), (m, 0)] + [(m + z * (i + 0.5), alto * (1 if i % 2 == 0 else -1)) for i in range(6)] + [(L - m, 0), (L, 0)]
    c.poli(pts) if False else c.add('<polyline points="' + " ".join(f"{a:.1f},{b:.1f}" for a, b in pts) + '"/>')
    c.fin()
    if etq:
        mx, my = (x1 + x2) / 2, (y1 + y2) / 2
        if abs(y2 - y1) < 1:
            c.txt(mx, my + lado * 14, etq, 12, MUTED)
        else:
            c.txt(mx + 10, my + 4, etq, 12, MUTED, "start")


def led(c, x1, y1, x2, y2, etq=""):
    L = c.grupo(x1, y1, x2, y2)
    a, b = L / 2 - 9, L / 2 + 9
    c.add(f'<line x1="0" y1="0" x2="{a}" y2="0"/><line x1="{b}" y1="0" x2="{L}" y2="0"/>')
    c.add(f'<polygon points="{a},-10 {a},10 {b},0" fill="#fde68a"/><line x1="{b}" y1="-10" x2="{b}" y2="10"/>')
    c.add(f'<line x1="{a+4}" y1="-14" x2="{a+12}" y2="-24"/><line x1="{a+10}" y1="-12" x2="{a+18}" y2="-22"/>')
    c.add(f'<polyline points="{a+9},-23 {a+12},-24 {a+11},-21"/><polyline points="{a+15},-21 {a+18},-22 {a+17},-19"/>')
    c.fin()
    if etq:
        c.txt((x1 + x2) / 2, (y1 + y2) / 2 + 26, etq, 12, MUTED, "middle")


def condensador(c, x1, y1, x2, y2, etq=""):
    L = c.grupo(x1, y1, x2, y2)
    m = L / 2
    c.add(f'<line x1="0" y1="0" x2="{m-4}" y2="0"/><line x1="{m+4}" y1="0" x2="{L}" y2="0"/><line x1="{m-4}" y1="-11" x2="{m-4}" y2="11"/><line x1="{m+4}" y1="-11" x2="{m+4}" y2="11"/>')
    c.fin()
    if etq:
        c.txt((x1 + x2) / 2 + 12, (y1 + y2) / 2 + 4, etq, 12, MUTED, "start")


def pulsador(c, x1, y1, x2, y2, etq=""):
    L = c.grupo(x1, y1, x2, y2)
    c.add(f'<line x1="0" y1="0" x2="16" y2="0"/><line x1="{L-16}" y1="0" x2="{L}" y2="0"/>')
    c.add(f'<circle cx="16" cy="0" r="3" fill="#fff"/><circle cx="{L-16}" cy="0" r="3" fill="#fff"/><line x1="10" y1="-13" x2="{L-10}" y2="-13"/><line x1="{L/2}" y1="-13" x2="{L/2}" y2="-24"/>')
    c.fin()
    if etq:
        c.txt((x1 + x2) / 2 + 14, (y1 + y2) / 2 + 4, etq, 12, MUTED, "start")


def cristal(c, x1, y1, x2, y2, etq=""):
    L = c.grupo(x1, y1, x2, y2)
    m = L / 2
    c.add(f'<line x1="0" y1="0" x2="{m-12}" y2="0"/><line x1="{m+12}" y1="0" x2="{L}" y2="0"/><line x1="{m-12}" y1="-12" x2="{m-12}" y2="12"/>')
    c.add(f'<line x1="{m+12}" y1="-12" x2="{m+12}" y2="12"/><rect x="{m-7}" y="-9" width="14" height="18" fill="#fff"/>')
    c.fin()
    if etq:
        c.txt((x1 + x2) / 2 + 20, (y1 + y2) / 2 + 4, etq, 12, MUTED, "start")


def gnd(c, x, y, etq=""):
    c.linea(x, y, x, y + 8)
    for i, w in enumerate((18, 12, 6)):
        c.linea(x - w / 2, y + 8 + i * 4, x + w / 2, y + 8 + i * 4)
    if etq:
        c.txt(x, y + 32, etq, 11, MUTED)


def vdd(c, x, y, etq="VDD"):
    c.linea(x, y, x, y - 10, VDDC)
    c.linea(x - 10, y - 10, x + 10, y - 10, VDDC, 3)
    c.txt(x, y - 16, etq, 12, VDDC, peso="bold")


def nodo(c, x, y):
    c.circ(x, y, 3.5)


def sonda(c, xj, yj, canal="CH1", d=1):
    """Sonda del osciloscopio DSO3D12 conectada al cable en (xj, yj), con su pinza de tierra. d=-1: hacia la izquierda."""
    nodo(c, xj, yj)
    by = yj - 30 - 40
    c.linea(xj, yj, xj, by + 40, SIG, 2)
    bx = xj - 10 if d > 0 else xj - 108
    c.rect(bx, by, 118, 40, SCOPE_FILL, INK, 1.5)
    c.txt(bx + 59, by + 17, "DSO3D12", 12, INK, peso="bold")
    c.txt(bx + 59, by + 33, f"{canal} · sonda ×10", 11, MUTED)
    xe = bx + 108 if d > 0 else bx
    xc = xj + 176 * d
    c.linea(xe, by + 20, xc, by + 20, SIG, 2)
    c.linea(xc, by + 20, xc, by + 52, SIG, 2)
    gnd(c, xc, by + 52)
    c.txt(xc + 14 * d, by + 66, "pinza GND", 11, MUTED, "start" if d > 0 else "end")


def barra(c, x, y):
    c.linea(x - 4, y + 7, x + 4, y - 7, WIRE, 1.5)


# ----------------------------------------------------------------------------------------------- el esquema
class Esquema:
    """El PIC como simbolo (solo los pines que se usan, con su numero real) y las piezas a cada lado."""

    def __init__(self, id_, titulo, clave, izq, der, notas, paso=88, ancho=980, aviso=None):
        self.id, self.titulo, self.p = id_, titulo, PICS[clave]
        self.izq, self.der, self.notas, self.paso, self.ancho, self.aviso = izq, der, notas, paso, ancho, aviso

    def pin(self, num):
        n, f = self.p["pines"][num]
        return n, f

    def dibujar(self):
        import textwrap
        p, paso = self.p, max(self.paso, 112)
        PASO[0] = paso
        filas = max(len(self.izq), len(self.der))
        cx, cw = self.ancho // 2, 200
        top = 118
        ch = filas * paso + 60
        lineas = []
        for n in self.notas:
            envuelto = textwrap.wrap(n, 132)
            lineas += [("• " if i == 0 else "   ") + t for i, t in enumerate(envuelto)]
        alto = top + ch + 40 + 21 * (len(lineas) + 1) + 30
        c = Lienzo(self.ancho, alto, f"{self.titulo} · {p['nombre']}", f"Esquema de conexion de {self.titulo} para {p['nombre']} ({p['paquete']}): " + "; ".join(self.notas[:2]))
        c.txt(24, 36, self.titulo, 22, INK, "start", "bold")
        c.txt(24, 60, f"{p['nombre']} · {p['paquete']} · reloj: {p['reloj']}", 14, MUTED, "start")
        c.txt(24, 80, f"Pines según {p['fuente']}. Solo se dibujan los pines usados.", 12, MUTED, "start")
        c.rect(cx - cw / 2, top, cw, ch, CHIP_FILL, INK, 2.5, 6)
        c.add(f'<path d="M{cx-14},{top} a14,14 0 0 0 28,0" fill="#fff" stroke="{INK}" stroke-width="2"/>')
        c.txt(cx, top + 34, p["nombre"], 17, INK, peso="bold")
        c.txt(cx, top + 52, p["paquete"], 12, MUTED)
        for lado, filas_l, sgn in (("izq", self.izq, -1), ("der", self.der, 1)):
            for i, fila in enumerate(filas_l):
                num, pieza = fila[0], fila[1]
                y = top + 60 + paso / 2 + i * paso
                x_ch = cx + sgn * cw / 2
                x0 = x_ch + sgn * 30
                nombre, _ = self.pin(num)
                if num == p["mclr"]:
                    nombre = "MCLR" if nombre == "MCLR" else f"MCLR ({nombre})"
                if len(fila) > 2:
                    nombre = fila[2]
                c.linea(x_ch, y, x0, y, WIRE, 2)
                c.txt(x_ch + sgn * 6, y - 5, str(num), 11, MUTED, "start" if sgn > 0 else "end")
                c.txt(x_ch - sgn * 8, y + 5, nombre, 13, INK, "end" if sgn > 0 else "start", "bold")
                if pieza:
                    pieza(c, x0, y, sgn, nombre)
        by = top + ch + 56
        c.rect(24, by - 18, self.ancho - 48, 21 * (len(lineas) + 1) + 10, NOTE_FILL, "#cbd5e1", 1, 6)
        c.txt(38, by, "Notas", 13, INK, "start", "bold")
        for i, t in enumerate(lineas):
            c.txt(38, by + 21 * (i + 1), t, 12.5, INK, "start")
        return c

    def guardar(self):
        c = self.dibujar()
        ruta = os.path.join(AQUI, f"{self.id}.svg")
        open(ruta, "w", encoding="utf-8", newline="\n").write(c.svg())
        return ruta


# ----------------------------------------------------------------------------------------------- piezas (se dibujan desde el final del pin, x0,y0; s = +1 derecha, -1 izquierda)
def p_vdd(c, x0, y0, s, nombre):
    xn = x0 + s * 34
    c.linea(x0, y0, xn, y0)
    nodo(c, xn, y0)
    vdd(c, xn, y0 - 30)
    c.linea(xn, y0 - 30, xn, y0)
    # condensador de desacoplo 100 nF a tierra
    condensador(c, xn, y0, xn, y0 + 50, "100 nF")
    gnd(c, xn, y0 + 50)
    c.txt(xn + s * 6, y0 - 34, "", 1)


def p_vss(c, x0, y0, s, nombre):
    xn = x0 + s * 34
    c.linea(x0, y0, xn, y0)
    c.linea(xn, y0, xn, y0 + 10)
    gnd(c, xn, y0 + 10)


def p_mclr(c, x0, y0, s, nombre):
    xn = x0 + s * 110
    c.linea(x0, y0, xn, y0)
    nodo(c, xn, y0)
    resistor(c, xn, y0, xn, y0 - 62, "10 kΩ")
    vdd(c, xn, y0 - 62)
    c.txt(xn, y0 + 22, "MCLRE = ON", 11, MUTED, "middle")


def p_led(c, x0, y0, s, nombre, escopio=False, r="330 Ω"):
    x1 = x0 + 78
    c.linea(x0, y0, x0 + 12, y0)
    if escopio:
        sonda(c, x0 + 12, y0)
    resistor(c, x0 + 12, y0, x0 + 66, y0, r)
    c.linea(x0 + 66, y0, x0 + 78, y0)
    led(c, x0 + 78, y0, x0 + 128, y0, "LED")
    c.linea(x0 + 128, y0, x0 + 144, y0)
    c.linea(x0 + 144, y0, x0 + 144, y0 + 26)
    gnd(c, x0 + 144, y0 + 26)


def p_led_sonda(c, x0, y0, s, nombre):
    p_led(c, x0, y0, s, nombre, escopio=True)


def p_pulsador(c, x0, y0, s, nombre):
    xn = x0 + s * 56
    c.linea(x0, y0, xn, y0)
    nodo(c, xn, y0)
    resistor(c, xn, y0, xn, y0 - 62, "10 kΩ")
    vdd(c, xn, y0 - 62)
    pulsador(c, xn, y0, xn, y0 + 50, "")
    c.txt(xn + s * 10, y0 + 24, "pulsador", 11, MUTED, "end" if s < 0 else "start")
    gnd(c, xn, y0 + 50)


def p_pot(c, x0, y0, s, nombre):
    xr = x0 + s * 90  # extremos del potenciometro
    c.linea(x0, y0, xr + s * 0, y0)
    xp = x0 + s * 84
    vdd(c, xp - s * 0, y0 - 58)
    resistor(c, xp, y0 + 52, xp, y0 - 58 + 0, "")
    c.txt(xp + s * 16, y0 - 36, "10 kΩ", 12, MUTED, "end" if s < 0 else "start")
    gnd(c, xp, y0 + 52)
    # cursor: flecha que va del cable del PIC al centro de la resistencia
    nodo(c, xp - s * 22, y0)
    c.linea(xp - s * 22, y0, xp - s * 8, y0)
    c.add(f'<polygon points="{xp - s*4},{y0} {xp - s*12},{y0-5} {xp - s*12},{y0+5}" fill="{WIRE}"/>')
    c.txt(xp - s * 22, y0 + 20, "cursor", 11, MUTED, "middle")


def p_bus_led(c, x0, y0, s, nombre):
    c.linea(x0, y0, x0 + 14, y0, WIRE, 4)
    barra(c, x0 + 7, y0)
    c.txt(x0 + 7, y0 - 12, "8", 11, MUTED)
    c.rect(x0 + 14, y0 - 30, 196, 60, PIECE_FILL, INK, 1.5)
    c.txt(x0 + 112, y0 - 8, "8 × (330 Ω + LED)", 12.5, INK, peso="bold")
    c.txt(x0 + 112, y0 + 10, "cada resistencia a su LED", 11, MUTED)
    c.txt(x0 + 112, y0 + 24, "y cada LED a tierra", 11, MUTED)
    c.linea(x0 + 112, y0 + 30, x0 + 112, y0 + 40)
    gnd(c, x0 + 112, y0 + 40)


def p_bus_sw(c, x0, y0, s, nombre):
    xn = x0 + s * 14
    c.linea(x0, y0, xn, y0, WIRE, 4)
    barra(c, x0 + s * 7, y0)
    c.txt(x0 + s * 7, y0 - 12, "8", 11, MUTED)
    c.rect(x0 + s * 14 - 196 if s < 0 else x0 + 14, y0 - 30, 196, 60, PIECE_FILL, INK, 1.5)
    bx = x0 + s * 14 + (-98 if s < 0 else 98)
    c.txt(bx, y0 - 8, "8 interruptores DIP", 12.5, INK, peso="bold")
    c.txt(bx, y0 + 10, "cada uno a tierra y con 10 kΩ", 11, MUTED)
    c.txt(bx, y0 + 24, "a VDD (8 resistencias)", 11, MUTED)


def p_usb(c, x0, y0, s, nombre, rol):
    """Caja del adaptador USB-serie; rol = 'TX' (el pin del PIC es TX: va a RXD) o 'RX' (viene de TXD)."""
    c.linea(x0, y0, x0 + 60, y0, SIG, 2)
    c.rect(x0 + 60, y0 - 22, 130, 44, SCOPE_FILL if False else PIECE_FILL, INK, 1.5)
    if rol == "TX":
        c.txt(x0 + 74, y0 + 5, "RXD", 13, INK, "start", "bold")
        c.txt(x0 + 62, y0 - 28, "← TX del PIC va a RXD", 11, MUTED, "start")
    else:
        c.txt(x0 + 74, y0 + 5, "TXD", 13, INK, "start", "bold")
        c.txt(x0 + 62, y0 + 38, "RX del PIC viene de TXD →", 11, MUTED, "start")
    c.txt(x0 + 170, y0 + 5, "USB-serie", 11, MUTED, "end")


def p_usb_tx(c, x0, y0, s, n):
    p_usb(c, x0, y0, s, n, "TX")


def p_usb_rx(c, x0, y0, s, n):
    p_usb(c, x0, y0, s, n, "RX")


def p_gnd_usb(c, x0, y0, s, nombre):
    """Tierra comun con el adaptador USB-serie."""
    c.linea(x0, y0, x0 + 34, y0)
    c.linea(x0 + 34, y0, x0 + 34, y0 + 10)
    gnd(c, x0 + 34, y0 + 10)
    c.txt(x0 + 46, y0 + 6, "tierra común con el GND del adaptador USB-serie", 11, MUTED, "start")


def p_xtal_1(c, x0, y0, s, nombre):
    """OSC1: el cristal baja hasta OSC2 y cada extremo lleva un condensador de 22 pF a tierra."""
    xn = x0 + s * 40
    c.linea(x0, y0, xn, y0)
    nodo(c, xn, y0)
    y2 = y0 + PASO[0]
    c.linea(xn, y0, xn, y0 + PASO[0] / 2 - 26)
    cristal(c, xn, y0 + PASO[0] / 2 - 26, xn, y0 + PASO[0] / 2 + 26)
    c.linea(xn, y0 + PASO[0] / 2 + 26, xn, y2)
    c.txt(xn + s * 40, y0 + PASO[0] / 2 + 4, "cristal 4 MHz", 12, MUTED, "start" if s > 0 else "end")
    c.linea(xn, y0, xn + s * 50, y0)
    condensador(c, xn + s * 50, y0, xn + s * 50, y0 + 38, "22 pF")
    gnd(c, xn + s * 50, y0 + 38)


def p_xtal_2(c, x0, y0, s, nombre):
    xn = x0 + s * 40
    c.linea(x0, y0, xn, y0)
    nodo(c, xn, y0)
    c.linea(xn, y0, xn + s * 50, y0)
    condensador(c, xn + s * 50, y0, xn + s * 50, y0 + 38, "22 pF")
    gnd(c, xn + s * 50, y0 + 38)


def p_pwm(c, x0, y0, s, nombre):
    c.linea(x0, y0, x0 + 12, y0)
    sonda(c, x0 + 12, y0)
    c.linea(x0 + 12, y0, x0 + 150, y0)
    c.txt(x0 + 160, y0 + 5, "PWM: frecuencia y ciclo de trabajo", 12, MUTED, "start")


def p_salida_nodo(c, x0, y0, s, nombre, etq="", sonda_=False):
    c.linea(x0, y0, x0 + 12, y0)
    if sonda_:
        sonda(c, x0 + 12, y0)
    c.linea(x0 + 12, y0, x0 + 120, y0)
    if etq:
        c.txt(x0 + 130, y0 + 5, etq, 12, MUTED, "start")


def p_i2c(c, x0, y0, s, nombre, linea, caja=False):
    xn = x0 + 70
    c.linea(x0, y0, x0 + 190, y0, SIG, 2)
    nodo(c, xn, y0)
    resistor(c, xn, y0, xn, y0 - 62, "4,7 kΩ")
    vdd(c, xn, y0 - 62)
    c.txt(x0 + 182, y0 - 8, linea, 12, INK, "end", "bold")
    if caja:
        c.rect(x0 + 190, y0 - 34, 200, 118 + 68, PIECE_FILL, INK, 1.5)
        c.txt(x0 + 290, y0 + 4 + 0, "", 1)
        c.txt(x0 + 290, y0 + 44, "PCF8574 · dirección 0x20", 13, INK, peso="bold")
        c.txt(x0 + 290, y0 + 62, "A0, A1, A2 y VSS a tierra", 11, MUTED)
        c.txt(x0 + 290, y0 + 78, "VDD a VDD (+100 nF)", 11, MUTED)
        c.txt(x0 + 290, y0 + 96, "P0–P7: 8 interruptores a tierra", 11, MUTED)
        c.txt(x0 + 290, y0 + 112, "(entrada con pull-up interno)", 11, MUTED)


def p_i2c_scl(c, x0, y0, s, n):
    p_i2c(c, x0, y0, s, n, "SCL", caja=True)


def p_i2c_sda(c, x0, y0, s, n):
    p_i2c(c, x0, y0, s, n, "SDA")


def p_nivel(c, x0, y0, s, nombre):
    """Entrada del medidor (lado izquierdo): la senal del generador, con la sonda del osciloscopio y un adaptador de nivel si hace falta."""
    X = lambda dx: x0 + s * dx
    c.linea(x0, y0, X(130), y0, SIG, 2)
    sonda(c, X(12), y0, "CH1", s)
    c.rect(X(130) - 150 if s < 0 else X(130), y0 - 26, 150, 52, PIECE_FILL, INK, 1.5)
    cxm = X(130) + s * 75
    c.txt(cxm, y0 - 5, "adaptador de nivel", 12, INK, peso="bold")
    c.txt(cxm, y0 + 13, "(si 3,3 V ≠ 5 V)", 11, MUTED)
    c.linea(X(280), y0, X(302), y0, SIG, 2)
    c.txt(X(310), y0 - 6, "RB0 (pin 6)", 12, INK, "end" if s < 0 else "start", "bold")
    c.txt(X(310), y0 + 10, "del PIC16F628A", 12, MUTED, "end" if s < 0 else "start")


# ----------------------------------------------------------------------------------------------- diagramas por prueba
def base_izq(clave, extra_antes=(), extra_despues=()):
    p = PICS[clave]
    filas = [(p["vdd"], p_vdd), (p["mclr"], p_mclr)]
    filas += list(extra_antes) + list(extra_despues)
    filas += [(p["vss"], p_vss)]
    return filas


def notas_base(clave, extra=()):
    p = PICS[clave]
    n = []
    otros = []
    if p["otros_vdd"]:
        otros.append(f"VDD ({p['otros_vdd']})")
    if p["otros_vss"]:
        otros.append(f"VSS ({p['otros_vss']})")
    if otros:
        n.append("Conecta también " + " y ".join(otros) + ": el chip tiene varios pines de alimentación.")
    n.append("Alimentación: la de la prueba documentada es 3,3 V desde el adaptador USB-serie; 5 V solo si el adaptador y el resto lo admiten. Anótala en el resultado.")
    if clave == "876a":
        n.append("El PIC16F876A no tiene oscilador interno: se necesita el cristal de 4 MHz con dos condensadores de 22 pF en OSC1 y OSC2 (pines 9 y 10).")
    n += list(extra)
    return n


def con_cristal(clave):
    """Filas izquierdas del PIC16F876A con el cristal (OSC1/OSC2)."""
    return [(9, p_xtal_1), (10, p_xtal_2)]


def t01(clave, led_pin):
    izq = base_izq(clave, extra_despues=con_cristal(clave) if clave == "876a" else [])
    izq.sort(key=lambda f: orden_izq(clave, f[0]))
    der = [(led_pin, p_led_sonda)]
    notas = notas_base(clave, [f"El LED en el pin {led_pin} ({PICS[clave]['pines'][led_pin][0]}) con 330 Ω; la sonda del osciloscopio en el mismo pin y la pinza a tierra.",
                               "Esperado: período de 1,000 s (500 ms encendido y 500 ms apagado). Medir con cursores a 100–200 ms/div."])
    if clave == "675":
        notas.append("PIC12F675: con ANSEL = 0 (los pines arrancan como analógicos). GP5 es solo digital; GP3 es MCLR con MCLRE = ON.")
    return Esquema(f"T01-parpadeo-{clave}", "T01 · Parpadeo de un LED", clave, izq, der, notas, 118)


def orden_izq(clave, num):
    """Orden de las filas de la izquierda: VDD, MCLR, resto por numero, VSS al final."""
    p = PICS[clave]
    if num == p["vdd"]:
        return -2
    if num == p["mclr"]:
        return -1
    if num == p["vss"]:
        return 999
    return num


def t02(clave, led_pin, btn_pin):
    izq = base_izq(clave, extra_despues=[(btn_pin, p_pulsador)] + (con_cristal(clave) if clave == "876a" else []))
    izq.sort(key=lambda f: orden_izq(clave, f[0]))
    der = [(led_pin, p_led_sonda)]
    nb, nl = PICS[clave]["pines"][btn_pin][0], PICS[clave]["pines"][led_pin][0]
    notas = notas_base(clave, [f"Pulsador en {nb} (pin {btn_pin}): 10 kΩ a VDD y el pulsador a tierra (reposo en alto, pulsado en bajo). LED en {nl} (pin {led_pin}).",
                               "La sonda del osciloscopio mide el LED: tiempo de respuesta al pulsar y rebotes (con el pulsador en la entrada se ven en un segundo canal si el DSO3D12 lo tiene)."])
    if clave == "675":
        notas.append("PIC12F675: GP4 es AN3: poner ANSEL = 0 para leerlo como digital.")
    if clave == "628a":
        notas.append("PIC16F628A: RB4 es entrada digital; los comparadores no afectan a PORTB.")
    return Esquema(f"T02-pulsador-{clave}", "T02 · Pulsador y LED", clave, izq, der, notas, 118)


def t03(clave):
    p = PICS[clave]
    if clave == "887":
        izq_p, der_p, ent, sal = (33, "RB0–RB7 (pines 33–40)"), (19, "RD0–RD7 (pines 19–22 y 27–30)"), "PORTB", "PORTD"
    elif clave == "876a":
        izq_p, der_p, ent, sal = (21, "RB0–RB7 (pines 21–28)"), (11, "RC0–RC7 (pines 11–18)"), "PORTB", "PORTC"
    else:
        izq_p, der_p, ent, sal = None, (6, "RB0–RB7 (pines 6–13)"), None, "PORTB"
    izq = base_izq(clave, extra_despues=([(izq_p[0], p_bus_sw, f"{ent} (RB0–RB7)")] if izq_p else []) + (con_cristal(clave) if clave == "876a" else []))
    izq.sort(key=lambda f: orden_izq(clave, f[0]))
    der = [(der_p[0], p_bus_led, f"{sal} (8 pines)")]
    notas = notas_base(clave)
    if izq_p:
        notas += [f"Entrada: {ent}, {izq_p[1]}, con 8 interruptores DIP. Salida: {sal}, {der_p[1]}, con 8 LED.",
                  f"Programa: {ent}.input(); {sal}.output(); {sal}.write({ent}.read()) y luego {sal}.write(x, máscara). Se comprueba LED por LED."]
    else:
        notas += [f"Solo salida: {sal}, {der_p[1]}, con 8 LED (el PIC16F628A no tiene otro puerto completo de 8 bits para copiar).",
                  f"Programa: {sal}.output(); {sal}.write(0xA5); {sal}.write(0x0F, 0x3C) debe dejar 0x8D. Se comprueba LED por LED o con el analizador."]
    notas.append("El dibujo agrupa los 8 hilos en un solo trazo (marca «8»): cada hilo va a su propia resistencia y LED o interruptor.")
    return Esquema(f"T03-puerto-{clave}", "T03 · Puerto completo (#53)", clave, izq, der, notas, 118)


def uart_pines(clave):
    return {"887": (25, 26), "876a": (17, 18), "628a": (8, 7)}[clave]  # (TX, RX)


def t04(clave, id_="T04-uart", titulo="T04 · UART a 9600 8N1", extra=(), con_led=None):
    tx, rx = uart_pines(clave)
    izq = base_izq(clave, extra_despues=[(rx, p_usb_rx)] + (con_cristal(clave) if clave == "876a" else []))
    izq.append((None, None))
    izq = [f for f in izq if f[0] is not None]
    izq.sort(key=lambda f: orden_izq(clave, f[0]))
    der = [(tx, p_usb_tx)]
    return None


def esquema_uart(clave, id_, titulo, extra=(), nombre_leds=False):
    """UART con el adaptador USB-serie: TX del PIC a RXD, RX del PIC desde TXD y tierra comun."""
    p = PICS[clave]
    tx, rx = uart_pines(clave)
    izq = base_izq(clave, extra_despues=(con_cristal(clave) if clave == "876a" else []) + list(extra))
    izq = [f for f in izq if f[0] != p["vss"]]
    izq.sort(key=lambda f: orden_izq(clave, f[0]))
    # los dos pines de UART van a la derecha, en filas contiguas, y el adaptador sale a su derecha
    der = [(tx, p_usb_tx), (rx, p_usb_rx), (p["vss"], p_gnd_usb)]
    notas = notas_base(clave, [f"TX del PIC (pin {tx}) a RXD del adaptador; RX del PIC (pin {rx}) desde TXD del adaptador; las tierras unidas.",
                               "Niveles TTL: no conectar un RS-232 directo. 9600 baudios, 8 bits, sin paridad, 1 de parada (PuTTY o similar)."])
    return Esquema(id_, titulo, clave, izq, der, notas, 100)


def t04e(clave):
    e = esquema_uart(clave, f"T04-uart-{clave}", "T04 · UART a 9600 8N1 (#72)")
    e.notas.append("Programa: saludo al arrancar y eco de cada carácter recibido; el PC debe ver exactamente los mismos bytes con la referencia y con PyxPic.")
    return e


def t05e(clave):
    if clave == "675":
        izq = base_izq(clave)
        izq.sort(key=lambda f: orden_izq(clave, f[0]))
        der = [(2, p_led_sonda)]
        notas = notas_base(clave, ["El PIC12F675 no tiene UART: el contador de arranques guardado en la EEPROM se muestra con destellos del LED en GP5 (N destellos = contador).",
                                   "Prueba: encender, contar los destellos, apagar y encender otra vez: el contador debe haber subido en 1 y conservarse tras apagar."])
        return Esquema("T05-eeprom-675", "T05 · EEPROM: contador que sobrevive al apagado", clave, izq, der, notas, 118)
    e = esquema_uart(clave, f"T05-eeprom-{clave}", "T05 · EEPROM: contador que sobrevive al apagado")
    e.notas.append("Programa: lee el contador de la EEPROM, lo envía por UART, lo incrementa y lo guarda. Encender, apagar y encender: 9, 10, 11… como en la prueba del K150 (#16).")
    return e


def t06e(clave):
    ent = {"887": 2, "876a": 2}[clave]
    e = esquema_uart(clave, f"T06-adc-{clave}", "T06 · ADC a UART", extra=[(ent, p_pot)])
    e.notas.append(f"Potenciómetro de 10 kΩ: extremos a VDD y tierra, cursor a AN0 (RA0, pin {ent}). Se mide la tensión del cursor con el osciloscopio o un multímetro y se compara con el valor enviado por UART.")
    return e


def t07e(clave):
    pin = {"887": 17, "876a": 13, "628a": 9}[clave]
    izq = base_izq(clave, extra_despues=(con_cristal(clave) if clave == "876a" else []))
    izq.sort(key=lambda f: orden_izq(clave, f[0]))
    der = [(pin, p_pwm)]
    nombre = PICS[clave]["pines"][pin][0]
    notas = notas_base(clave, [f"La salida del PWM es CCP1 en {nombre} (pin {pin}). Sonda del osciloscopio directamente en el pin.",
                               "Medir con la medición automática del DSO3D12: frecuencia y ciclo de trabajo, con la referencia y con PyxPic y los mismos ajustes de periodo y ciclo."])
    return Esquema(f"T07-pwm-{clave}", "T07 · PWM con CCP", clave, izq, der, notas, 118)


def t08():
    """Medidor de pulsos (#90): PIC16F628A genera, PIC16F887 mide por CCP1 y reporta por UART."""
    p = PICS["887"]
    izq = [(p["vdd"], p_vdd), (p["mclr"], p_mclr), (17, p_nivel)]
    izq.sort(key=lambda f: orden_izq("887", f[0]))
    der = [(25, p_usb_tx), (p["vss"], p_gnd_usb)]
    notas = notas_base("887", [
        "PIC16F887 = medidor: captura con CCP1 (RC2, pin 17) y envía por UART (RC6/TX, pin 25) al PC. El mismo firmware medidor para las dos versiones.",
        "PIC16F628A = generador (referencia XC8 o PyxPic): su RB0 (pin 6) va al RC2 del medidor, directo o con un adaptador de nivel si trabajan a tensiones distintas (#90).",
        "Tierra común entre los dos PIC, el adaptador USB-serie y la pinza del osciloscopio. Probar el 16F628A primero a 3,3 V y luego a 5 V con los mismos .hex.",
        "La sonda del DSO3D12 en RB0 del 16F628A da la medida independiente para comparar con lo que reporta el medidor."])
    e = Esquema("T08-medidor-pulsos", "T08 · Medidor de pulsos entre dos PIC (#90)", "887", izq, der, notas, 118, ancho=1160)
    e.p = dict(p, nombre="PIC16F887 (medidor)")
    return e


def t09e(clave):
    scl, sda = {"887": (18, 23), "876a": (14, 15)}[clave]
    salida, rotulo = {"887": (19, "PORTD (pines 19–22 y 27–30)"), "876a": (21, "PORTB (pines 21–28)")}[clave]
    izq = base_izq(clave, extra_despues=(con_cristal(clave) if clave == "876a" else []))
    izq.sort(key=lambda f: orden_izq(clave, f[0]))
    der = [(scl, p_i2c_scl), (sda, p_i2c_sda), (salida, p_bus_led, rotulo.split(" (")[0] + " (8 pines)")]
    notas = notas_base(clave, [
        f"Bus I²C: SCL en RC3 (pin {scl}) y SDA en RC4 (pin {sda}), cada línea con 4,7 kΩ a VDD, y hasta el PCF8574 (dirección 0x20: A0, A1 y A2 a tierra).",
        f"PCF8574: P0–P7 con 8 interruptores a tierra (su entrada tiene pull-up interno). El PIC copia su lectura a {rotulo} con 8 LED (como examples/python/i2c/leer_pcf8574.py).",
        "El PCF8574 se alimenta de VDD y tierra y lleva 100 nF cerca de su alimentación. Se comprueban las direcciones del escáner y los datos leídos."])
    return Esquema(f"T09-i2c-{clave}", "T09 · I²C: PCF8574 (#84)", clave, izq, der, notas, 118, ancho=1160)


# ----------------------------------------------------------------------------------------------- pinout de cada PIC con lo que se usa en cada pin
USO = {
    "887": {1: "MCLR: 10 kΩ a VDD", 2: "T06 pot (AN0)", 11: "VDD", 12: "VSS", 31: "VSS", 32: "VDD", 17: "T07 PWM · T08 captura", 18: "T09 SCL", 23: "T09 SDA", 25: "UART TX (T04–T06, T08)",
            26: "UART RX", 19: "T01·T02 LED · T03/T09 LED (PORTD)", 20: "T03/T09 LED", 21: "T03/T09 LED", 22: "T03/T09 LED", 27: "T03/T09 LED", 28: "T03/T09 LED", 29: "T03/T09 LED", 30: "T03/T09 LED",
            33: "T02 pulsador · T03 interruptor (PORTB)", 34: "T03 interruptor", 35: "T03 interruptor", 36: "T03 interruptor", 37: "T03 interruptor", 38: "T03 interruptor", 39: "T03 interruptor", 40: "T03 interruptor"},
    "876a": {1: "MCLR: 10 kΩ a VDD", 2: "T06 pot (AN0)", 8: "VSS", 9: "cristal 4 MHz", 10: "cristal 4 MHz", 13: "T07 PWM", 14: "T09 SCL", 15: "T09 SDA", 17: "UART TX", 18: "UART RX", 19: "VSS",
             20: "VDD", 21: "T01·T02 LED · T03 interruptor", 22: "T02 pulsador", 11: "T03 LED (PORTC)"},
    "628a": {4: "MCLR: 10 kΩ a VDD", 5: "VSS", 6: "T01·T02 LED · T08 salida", 7: "UART RX", 8: "UART TX", 9: "T07 PWM", 10: "T02 pulsador", 14: "VDD"},
    "675": {1: "VDD", 2: "T01·T02·T05 LED", 3: "T02 pulsador", 4: "MCLR: 10 kΩ a VDD", 8: "VSS"},
}


def pinout(clave):
    p = PICS[clave]
    n, mitad = p["total"], p["total"] // 2
    alto_fila = 26
    c = Lienzo(980, 150 + mitad * alto_fila + 130, f"Pinout {p['nombre']}", f"Patillaje del {p['nombre']} ({p['paquete']}) con el uso de cada pin en las pruebas de hardware")
    c.txt(24, 36, f"{p['nombre']} · {p['paquete']}", 22, INK, "start", "bold")
    c.txt(24, 60, f"Pines según {p['fuente']}; el uso es el de las pruebas T01–T09 (docs/pruebas-hardware.md).", 13, MUTED, "start")
    cx, cw, top = 490, 120, 100
    alto = mitad * alto_fila + 16
    c.rect(cx - cw / 2, top, cw, alto, CHIP_FILL, INK, 2.5, 6)
    c.add(f'<path d="M{cx-14},{top} a14,14 0 0 0 28,0" fill="#fff" stroke="{INK}" stroke-width="2"/>')
    c.add(f'<text x="{cx}" y="{top + alto/2}" font-size="16" font-weight="bold" fill="{INK}" text-anchor="middle" {FONT} transform="rotate(-90 {cx} {top + alto/2})">{p["nombre"]}</text>')
    uso = USO[clave]
    for i in range(mitad):
        y = top + 8 + alto_fila / 2 + i * alto_fila
        for num, sgn in ((i + 1, -1), (n - i, 1)):
            nombre, funcs = p["pines"][num]
            xch = cx + sgn * cw / 2
            c.linea(xch, y, xch + sgn * 18, y, INK, 2)
            c.txt(xch + sgn * 7 * 1, y - 4, str(num), 10, MUTED, "start" if sgn > 0 else "end")
            texto = nombre + (" / " + "/".join(funcs[:3]) if funcs else "")
            c.txt(xch + sgn * 26, y + 4, texto, 12, INK, "start" if sgn > 0 else "end", "bold" if num in uso else "normal")
            if num in uso:
                c.txt(xch + sgn * (26 + 7 * len(texto) + 12), y + 4, "◄ " + uso[num] if sgn > 0 else uso[num] + " ►", 12, SIG, "start" if sgn > 0 else "end", "bold")
    c.txt(24, top + alto + 40, "Los pines marcados con ◄ / ► son los que usan las pruebas; el resto queda libre. Conecta todos los VDD y VSS del chip.", 12, MUTED, "start")
    ruta = os.path.join(AQUI, f"02-pinout-{p['nombre'].lower()}.svg")
    open(ruta, "w", encoding="utf-8", newline="\n").write(c.svg())
    return ruta


# ----------------------------------------------------------------------------------------------- figuras pictograficas
def icono_doc(c, x, y, s=1):
    c.add(f'<g transform="translate({x} {y}) scale({s})" fill="#fff" stroke="{INK}" stroke-width="2"><path d="M0,0 h26 l10,10 v40 h-36 z"/><path d="M26,0 v10 h10"/>'
          f'<line x1="7" y1="22" x2="29" y2="22"/><line x1="7" y1="30" x2="29" y2="30"/><line x1="7" y1="38" x2="22" y2="38"/></g>')


def icono_engrane(c, x, y):
    c.add(f'<g transform="translate({x} {y})" fill="#fff" stroke="{INK}" stroke-width="2"><circle cx="18" cy="25" r="10"/><circle cx="18" cy="25" r="4"/>'
          + "".join(f'<line x1="18" y1="25" x2="{18 + 17*math.cos(math.radians(a)):.1f}" y2="{25 + 17*math.sin(math.radians(a)):.1f}" stroke-width="5"/>' for a in range(0, 360, 45)) + "</g>")


def icono_chip(c, x, y):
    c.add(f'<g transform="translate({x} {y})" fill="#fff" stroke="{INK}" stroke-width="2"><rect x="6" y="6" width="30" height="38" rx="3" fill="{CHIP_FILL}"/>'
          + "".join(f'<line x1="0" y1="{12+i*10}" x2="6" y2="{12+i*10}"/><line x1="36" y1="{12+i*10}" x2="42" y2="{12+i*10}"/>' for i in range(3)) + '<path d="M15,6 a6,6 0 0 0 12,0"/></g>')


def icono_onda(c, x, y):
    c.add(f'<g transform="translate({x} {y})" fill="#fff" stroke="{INK}" stroke-width="2"><rect x="0" y="4" width="46" height="38" rx="4" fill="{SCOPE_FILL}"/>'
          f'<polyline points="5,28 12,28 12,14 24,14 24,28 36,28 36,14 41,14" stroke="{SIG}" stroke-width="2.5"/></g>')


def icono_check(c, x, y, ok=True):
    col = "#15803d" if ok else VDDC
    sim = '<polyline points="8,26 18,36 38,12" stroke-width="5"/>' if ok else '<line x1="10" y1="12" x2="36" y2="38" stroke-width="5"/><line x1="36" y1="12" x2="10" y2="38" stroke-width="5"/>'
    c.add(f'<g transform="translate({x} {y})" fill="none" stroke="{col}" stroke-linecap="round" stroke-linejoin="round">{sim}</g>')


def paso(c, x, y, w, icono, n, etq, sub):
    c.rect(x, y, w, 128, PIECE_FILL, INK, 1.5, 8)
    c.circ(x + 16, y + 16, 12, "#1f2937")
    c.txt(x + 16, y + 21, str(n), 13, "#ffffff", peso="bold")
    icono(c, x + w / 2 - 22, y + 24)
    c.txt(x + w / 2, y + 92, etq, 13, INK, peso="bold")
    c.txt(x + w / 2, y + 110, sub, 11, MUTED)


def flecha(c, x1, y1, x2, y2):
    c.linea(x1, y1, x2, y2, INK, 2.5)
    ang = math.atan2(y2 - y1, x2 - x1)
    a1, a2 = ang + math.radians(150), ang - math.radians(150)
    pts = [(x2, y2), (x2 + 11 * math.cos(a1), y2 + 11 * math.sin(a1)), (x2 + 11 * math.cos(a2), y2 + 11 * math.sin(a2))]
    c.add('<polygon points="' + " ".join(f"{x:.1f},{y:.1f}" for x, y in pts) + f'" fill="{INK}"/>')


def procedimiento():
    c = Lienzo(1060, 560, "Procedimiento de las pruebas en hardware", "Primero la referencia con XC8 o PIC-AS, grabada y medida; despues PyxPic con el mismo programador e instrumento; al final se comparan")
    c.txt(24, 36, "Procedimiento de cada prueba", 22, INK, "start", "bold")
    c.txt(24, 60, "Primero la herramienta oficial; después PyxPic, con el mismo programador y el mismo instrumento.", 13, MUTED, "start")
    ancho, sep, x0 = 176, 34, 24
    c.txt(x0, 102, "1 · REFERENCIA — MPLAB XC8 / PIC-AS", 14, "#1d4ed8", "start", "bold")
    pasos1 = [(icono_doc, "Escribir", "C (XC8) o PIC-AS"), (icono_engrane, "Compilar", "xc8-cc / pic-as"), (icono_chip, "Grabar", "programador K150"), (icono_onda, "Medir", "osciloscopio DSO3D12")]
    for i, (ic, e, s) in enumerate(pasos1):
        paso(c, x0 + i * (ancho + sep), 112, ancho, ic, i + 1, e, s)
        if i < 3:
            flecha(c, x0 + i * (ancho + sep) + ancho + 4, 176, x0 + (i + 1) * (ancho + sep) - 4, 176)
    xe = x0 + 4 * (ancho + sep) - 20
    c.rect(xe, 112, 140, 128, "#ecfdf5", "#15803d", 1.5, 8)
    c.txt(xe + 70, 150, "¿Funciona", 13, INK, peso="bold")
    c.txt(xe + 70, 168, "como se espera?", 13, INK, peso="bold")
    c.txt(xe + 70, 200, "No: revisar el montaje.", 11, MUTED)
    c.txt(xe + 70, 216, "No se prueba PyxPic.", 11, MUTED)
    flecha(c, x0 + 3 * (ancho + sep) + ancho + 4, 176, xe - 4, 176)
    # bajada
    c.linea(xe + 70, 240, xe + 70, 286, INK, 2.5)
    c.txt(xe + 78, 270, "sí", 12, "#15803d", "start", "bold")
    c.linea(xe + 70, 286, x0 + ancho / 2, 286, INK, 2.5)
    c.txt(x0 + ancho / 2 + 16, 322, "2 · PYXPIC — el mismo comportamiento", 14, "#15803d", "start", "bold")
    pasos2 = [(icono_doc, "Escribir", "Python, BASIC o C"), (icono_engrane, "Compilar", "pyxpic build"), (icono_chip, "Grabar", "mismo K150"), (icono_onda, "Medir", "mismo DSO3D12")]
    for i, (ic, e, s) in enumerate(pasos2):
        paso(c, x0 + i * (ancho + sep), 332, ancho, ic, i + 5, e, s)
        if i < 3:
            flecha(c, x0 + i * (ancho + sep) + ancho + 4, 396, x0 + (i + 1) * (ancho + sep) - 4, 396)
    flecha(c, x0 + ancho / 2, 286, x0 + ancho / 2, 330)
    flecha(c, x0 + 3 * (ancho + sep) + ancho + 4, 396, xe - 4, 396)
    c.rect(xe, 332, 140, 128, "#fef2f2" if False else PIECE_FILL, INK, 1.5, 8)
    c.txt(xe + 70, 366, "9 · Comparar", 13, INK, peso="bold")
    icono_check(c, xe + 18, 380, True)
    icono_check(c, xe + 76, 380, False)
    c.txt(xe + 40, 440, "coincide", 11, "#15803d", peso="bold")
    c.txt(xe + 100, 440, "difiere", 11, VDDC, peso="bold")
    c.txt(24, 500, "Criterios: bytes de UART idénticos · niveles y EEPROM idénticos · período o frecuencia dentro de ±1 % entre ambas y respecto a lo esperado.", 12.5, INK, "start")
    c.txt(24, 522, "«Difiere» = un hallazgo: issue aparte con las dos medidas y los dos .hex. Se guarda un archivo de resultados por prueba y PIC (hardware/Txx/resultados/).", 12.5, INK, "start")
    return guardar(c, "00-procedimiento.svg")


def guardar(c, nombre):
    ruta = os.path.join(AQUI, nombre)
    open(ruta, "w", encoding="utf-8", newline="\n").write(c.svg())
    return ruta


def equipo():
    c = Lienzo(1060, 640, "Equipo de las pruebas en hardware", "PC con USB, programador K150, placa con el PIC, adaptador USB-serie y osciloscopio DSO3D12 con sus conexiones")
    c.txt(24, 36, "Equipo y conexiones", 22, INK, "start", "bold")
    c.txt(24, 60, "Qué se conecta a qué en el banco de pruebas.", 13, MUTED, "start")

    def caja(x, y, w, h, tit, sub, fill=PIECE_FILL):
        c.rect(x, y, w, h, fill, INK, 1.8, 8)
        c.txt(x + w / 2, y + 28, tit, 15, INK, peso="bold")
        for i, t in enumerate(sub):
            c.txt(x + w / 2, y + 50 + 18 * i, t, 12, MUTED)

    caja(410, 90, 240, 96, "PC", ["MPLAB XC8 · PIC-AS · pyxpic", "MicroBrn (K150) · terminal serie"], "#eff6ff")
    caja(40, 290, 270, 120, "Programador K150", ["zócalo ZIF: el PIC se coloca aquí", "para grabar y luego se pasa", "a la placa de pruebas"])
    caja(405, 290, 250, 130, "Placa de pruebas con el PIC", ["PIC en protoboard o zócalo", "alimentación 3,3 V (o 5 V)", "LED, pulsador, potenciómetro", "10 kΩ en MCLR · 100 nF"], "#ecfdf5")
    caja(750, 290, 270, 120, "Adaptador USB-serie", ["CP210x u otro (niveles TTL)", "TXD ↔ RX del PIC", "RXD ↔ TX del PIC · GND común"])
    caja(405, 500, 250, 90, "Osciloscopio DSO3D12", ["sonda ×10 en el pin medido", "pinza a GND de la placa"], SCOPE_FILL)

    def con(pts, etq, tx, ty, ancla="middle", punteada=False):
        c.add(f'<polyline points="{" ".join(f"{x},{y}" for x, y in pts)}" fill="none" stroke="{INK}" stroke-width="2.5" stroke-linejoin="round"' + (' stroke-dasharray="7 6"' if punteada else "") + "/>")
        c.txt(tx, ty, etq, 12, INK, ancla, peso="bold")

    con([(445, 186), (445, 238), (175, 238), (175, 290)], "USB", 310, 230)
    con([(615, 186), (615, 238), (885, 238), (885, 290)], "USB", 750, 230)
    con([(310, 350), (405, 350)], "se pasa el chip", 357, 340, punteada=True)
    con([(655, 350), (750, 350)], "UART", 702, 340)
    con([(530, 420), (530, 500)], "sonda + pinza", 540, 462, "start")
    c.rect(24, 456, 340, 70, NOTE_FILL, "#cbd5e1", 1, 6)
    c.txt(36, 478, "El PC no se conecta a la placa: solo al K150", 12, INK, "start")
    c.txt(36, 496, "(para grabar) y al adaptador USB-serie (para la UART).", 12, INK, "start")
    c.txt(36, 514, "El K150 no queda conectado a la placa al medir.", 12, INK, "start")
    c.txt(24, 615, "Anota en cada resultado: modelo del PIC, versión de MicroBrn, adaptador, tensión de alimentación y ajustes del osciloscopio.", 12, INK, "start")
    return guardar(c, "01-equipo.svg")


# ----------------------------------------------------------------------------------------------- todo
def main():
    hechos = [procedimiento(), equipo()]
    for k in ("887", "876a", "628a", "675"):
        hechos.append(pinout(k))
    hechos += [t01("887", 19).guardar(), t01("876a", 21).guardar(), t01("628a", 6).guardar(), t01("675", 2).guardar()]
    hechos += [t02("887", 19, 33).guardar(), t02("876a", 21, 22).guardar(), t02("628a", 6, 10).guardar(), t02("675", 2, 3).guardar()]
    hechos += [t03(k).guardar() for k in ("887", "876a", "628a")]
    hechos += [t04e(k).guardar() for k in ("887", "876a", "628a")]
    hechos += [t05e(k).guardar() for k in ("887", "876a", "628a", "675")]
    hechos += [t06e(k).guardar() for k in ("887", "876a")]
    hechos += [t07e(k).guardar() for k in ("887", "876a", "628a")]
    hechos += [t08().guardar()]
    hechos += [t09e(k).guardar() for k in ("887", "876a")]
    for h in hechos:
        print(os.path.relpath(h, RAIZ))
    print(len(hechos), "diagramas")


if __name__ == "__main__":
    main()
