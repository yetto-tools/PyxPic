"""La hoja SVG y las constantes de estilo (colores por funcion, tipografias)."""
from html import escape

# colores por funcion (los del dialogo ICSP de PicBrnCraft: VPP naranja, VDD rojo, GND oscuro, datos azul/violeta)
C_VDD, C_GND, C_RESET, C_OUT, C_TX, C_RX, C_SIG = "#dc2626", "#1f2937", "#e08600", "#16a34a", "#2563eb", "#7c3aed", "#0891b2"
C_GPIO, C_FLASH, C_NC, C_ESP = "#475569", "#9ca3af", "#cbd5e1", "#0f766e"
COLOR_TIPO = {"power": C_VDD, "gnd": C_GND, "reset": C_RESET, "gpio": C_GPIO, "especial": C_ESP, "flash": C_FLASH, "nc": C_NC}
TXT, MUTE, LINEA = "#1f2937", "#64748b", "#cbd5e1"
FONT = 'font-family="Segoe UI, Helvetica, Arial, sans-serif"'
MONO = 'font-family="Consolas, Menlo, monospace"'


class Hoja:
    """Un SVG: acumula elementos y los escribe con <title>/<desc> (accesibilidad) y los degradados que usan las piezas."""

    def __init__(self, ancho, alto, titulo, descr):
        self.w, self.h, self.titulo, self.descr, self.o = ancho, alto, titulo, descr, []

    def add(self, s):
        self.o.append(s)

    def txt(self, x, y, s, tam=13, color=TXT, ancla="start", peso="normal", fam=FONT, extra=""):
        self.add(f'<text x="{x:.1f}" y="{y:.1f}" font-size="{tam}" fill="{color}" text-anchor="{ancla}" font-weight="{peso}" {fam} {extra}>{escape(str(s))}</text>')

    def rect(self, x, y, w, h, fill="#fff", stroke=LINEA, sw=1, rx=6, extra=""):
        self.add(f'<rect x="{x:.1f}" y="{y:.1f}" width="{w:.1f}" height="{h:.1f}" rx="{rx}" fill="{fill}" stroke="{stroke}" stroke-width="{sw}" {extra}/>')

    def circ(self, x, y, r, fill, stroke="none", sw=1):
        self.add(f'<circle cx="{x:.1f}" cy="{y:.1f}" r="{r}" fill="{fill}" stroke="{stroke}" stroke-width="{sw}"/>')

    def linea(self, x1, y1, x2, y2, color, w=2, cap="round"):
        self.add(f'<line x1="{x1:.1f}" y1="{y1:.1f}" x2="{x2:.1f}" y2="{y2:.1f}" stroke="{color}" stroke-width="{w}" stroke-linecap="{cap}"/>')

    def cable(self, pts, color, w=4):
        """Cable ortogonal con halo blanco: donde se cruza con otro se lee como un puente."""
        p = " ".join(f"{x:.1f},{y:.1f}" for x, y in pts)
        self.add(f'<polyline points="{p}" fill="none" stroke="#fff" stroke-width="{w + 4}" stroke-linejoin="round" stroke-linecap="round"/>')
        self.add(f'<polyline points="{p}" fill="none" stroke="{color}" stroke-width="{w}" stroke-linejoin="round" stroke-linecap="round"/>')

    def nodo(self, x, y, color):
        self.circ(x, y, 4.5, color, "#fff", 1.5)

    def svg(self, fondo="#f1f5f9"):
        defs = ('<defs><radialGradient id="led" cx="35%" cy="30%" r="75%"><stop offset="0" stop-color="#fecaca"/><stop offset="0.45" stop-color="#ef4444"/><stop offset="1" stop-color="#b91c1c"/></radialGradient>'
                '<linearGradient id="metal" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#e5e7eb"/><stop offset="1" stop-color="#9ca3af"/></linearGradient>'
                '<linearGradient id="pcb" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#1e40af"/><stop offset="1" stop-color="#1e3a8a"/></linearGradient>'
                '<linearGradient id="oro" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fde68a"/><stop offset="1" stop-color="#b45309"/></linearGradient></defs>')
        return (f'<?xml version="1.0" encoding="UTF-8"?>\n<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {self.w} {self.h}" width="{self.w}" height="{self.h}" role="img" aria-labelledby="t d">\n'
                f'<title id="t">{escape(self.titulo)}</title><desc id="d">{escape(self.descr)}</desc>\n{defs}\n<rect width="100%" height="100%" fill="{fondo}"/>\n' + "\n".join(self.o) + "\n</svg>\n")


def pastilla(h, x, y, ancho, color, texto, lado):
    """Etiqueta de pata: «numero nombre» en un rectangulo del color de la funcion. x es el borde pegado al chip."""
    x0 = x - ancho if lado < 0 else x
    h.rect(x0, y - 9, ancho, 18, color, "none", 0, 9)
    h.txt(x0 + ancho / 2, y + 4.5, texto, 11.5, "#fff", "middle", "bold")
