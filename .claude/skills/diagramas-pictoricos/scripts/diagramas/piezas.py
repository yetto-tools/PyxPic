"""Piezas reconocibles (no simbolos): resistencia con su codigo de colores, LED, condensador, pulsador, potenciometro, sonda del osciloscopio,
fuente y adaptador USB-serie. Todas se dibujan en coordenadas de la hoja y centradas en (x, y) salvo que se diga otra cosa."""
from .hoja import C_GND, C_SIG, C_TX, C_VDD, FONT, MUTE, TXT

BANDAS = {"negro": "#111111", "marron": "#7c4a21", "rojo": "#dc2626", "naranja": "#f97316", "amarillo": "#facc15", "verde": "#16a34a", "azul": "#2563eb",
          "violeta": "#7c3aed", "gris": "#9ca3af", "blanco": "#ffffff", "oro": "#c9a227"}
VALORES = {"330": ("naranja", "naranja", "marron", "oro"), "220": ("rojo", "rojo", "marron", "oro"), "1k": ("marron", "negro", "rojo", "oro"),
           "10k": ("marron", "negro", "naranja", "oro"), "4k7": ("amarillo", "violeta", "rojo", "oro"), "22k": ("rojo", "rojo", "naranja", "oro")}
ETIQUETA = {"330": "330 Ω", "220": "220 Ω", "1k": "1 kΩ", "10k": "10 kΩ", "4k7": "4,7 kΩ", "22k": "22 kΩ"}


def resistencia(h, x, y, valor, vertical=False, etq=True, etq_pos=None):
    """Resistencia de carbon con su codigo de colores, centrada en (x, y). 68 px de largo con patas.
    etq_pos: «arriba»/«abajo» (horizontal) o «izq»/«der» (vertical); por defecto arriba o derecha."""
    h.add(f'<g transform="translate({x:.1f} {y:.1f}) rotate({90 if vertical else 0})">')
    h.add('<line x1="-34" y1="0" x2="34" y2="0" stroke="#9ca3af" stroke-width="3" stroke-linecap="round"/>')
    h.add('<rect x="-22" y="-8" width="44" height="16" rx="7" fill="#e8d5a8" stroke="#a8884a" stroke-width="1"/>')
    for i, b in enumerate(VALORES[valor]):
        bx = -15 + i * 9 + (4 if i == 3 else 0)
        h.add(f'<rect x="{bx}" y="-8" width="4" height="16" fill="{BANDAS[b]}"/>')
    h.add("</g>")
    if etq:
        if vertical:
            izq = etq_pos == "izq"
            h.txt(x + (-14 if izq else 14), y + 4, ETIQUETA[valor], 12, MUTE, "end" if izq else "start")
        else:
            h.txt(x, y + (24 if etq_pos == "abajo" else -16), ETIQUETA[valor], 12, MUTE, "middle")


def led(h, x, y, etq="LED", espejo=False):
    """LED de 5 mm visto desde arriba. Normal: pata larga (anodo, +) a la derecha y borde plano (catodo, -) a la izquierda.
    espejo=True los invierte (para una cadena que va hacia la derecha: el anodo mira a la resistencia, que queda a su izquierda)."""
    sg = -1 if espejo else 1
    h.add('<line x1="%.1f" y1="%.1f" x2="%.1f" y2="%.1f" stroke="#9ca3af" stroke-width="3" stroke-linecap="round"/>' % (x - sg * 26, y, x - sg * 8, y))
    h.add('<line x1="%.1f" y1="%.1f" x2="%.1f" y2="%.1f" stroke="#9ca3af" stroke-width="3" stroke-linecap="round"/>' % (x + sg * 8, y, x + sg * 36, y))
    h.add(f'<path d="M{x-sg*13},{y-15} a15,15 0 1 {1 if sg > 0 else 0} 0,30 z" fill="#b91c1c"/>')
    h.add(f'<circle cx="{x}" cy="{y}" r="13" fill="url(#led)" stroke="#991b1b" stroke-width="1.5"/>')
    h.add(f'<line x1="{x-sg*11}" y1="{y-10}" x2="{x-sg*11}" y2="{y+10}" stroke="#7f1d1d" stroke-width="2"/>')
    h.txt(x - sg * 22, y - 9, "−", 13, C_GND, "middle", "bold")
    h.txt(x + sg * 24, y - 9, "+", 13, C_VDD, "middle", "bold")
    h.txt(x, y + 32, etq, 12, MUTE, "middle")


def condensador(h, x, y, etq="100 nF", marca="104"):
    """Condensador ceramico (disco naranja con su marca: «104» = 100 nF, «22p» = 22 pF) entre dos patas verticales."""
    h.add('<line x1="%.1f" y1="%.1f" x2="%.1f" y2="%.1f" stroke="#9ca3af" stroke-width="3" stroke-linecap="round"/>' % (x, y - 30, x, y + 30))
    h.add(f'<circle cx="{x}" cy="{y}" r="11" fill="#d97706" stroke="#92400e" stroke-width="1.2"/><text x="{x}" y="{y+3.5}" font-size="8" text-anchor="middle" fill="#fff" font-weight="bold" {FONT}>{marca}</text>')
    if etq:
        h.txt(x + 18, y + 4, etq, 12, MUTE, "start")


def pulsador(h, x, y, etq="Pulsador"):
    """Pulsador tactil de 6 mm: cuerpo gris, boton redondo y cuatro patas. Las dos patas de la izquierda estan unidas por dentro, igual las de la derecha."""
    h.rect(x - 16, y - 16, 32, 32, "#374151", "#111827", 1.2, 4)
    h.circ(x, y, 9, "#9ca3af", "#4b5563", 1.2)
    h.circ(x, y, 5, "#d1d5db")
    for dx in (-22, 22):
        for dy in (-10, 10):
            h.linea(x + dx, y + dy, x + dx * 0.73, y + dy, "#9ca3af", 3)
    h.txt(x, y + 32, etq, 12, MUTE, "middle")


def potenciometro(h, x, y, etq="Potenciómetro 10 kΩ"):
    """Trimmer azul visto desde arriba con tornillo de laton. Patas abajo: 1 (a VDD), 2 (cursor), 3 (a GND). Devuelve las x de las tres patas y la y de la punta."""
    h.rect(x - 18, y - 18, 36, 36, "#2563eb", "#1e3a8a", 1.2, 4)
    h.circ(x, y, 12, "url(#oro)", "#92400e", 1.2)
    h.linea(x - 7, y + 5, x + 7, y - 5, "#78350f", 2.5)
    xs = [x - 12, x, x + 12]
    for px in xs:
        h.linea(px, y + 18, px, y + 30, "#9ca3af", 3)
    for i, px in enumerate(xs):
        h.txt(px, y + 44, str(i + 1), 10.5, MUTE, "middle")
    h.txt(x, y - 26, etq, 11.5, MUTE, "middle")
    return xs, y + 30


def sonda(h, xj, yj, canal="CH1", clip_x=None, clip_y=None, modelo="DSO3D12", lado=-1):
    """Sonda del osciloscopio: punta en el nodo (xj, yj); la caja queda abajo, a la izquierda (lado=-1) o a la derecha (lado=1),
    y la pinza de tierra baja a (clip_x, clip_y). Devuelve la y del borde inferior de la caja (para reservar sitio)."""
    by = yj + 46
    bx = xj - 156 if lado < 0 else xj + 28
    borde = bx + 128 if lado < 0 else bx
    h.cable([(xj, yj + 14), (xj, by + 14), (borde, by + 14)], "#eab308", 3)
    h.add(f'<g transform="translate({xj} {yj})"><polygon points="0,0 -4,10 4,10" fill="#9ca3af" stroke="#4b5563" stroke-width="1"/><rect x="-6" y="10" width="12" height="16" rx="3" fill="#475569"/></g>')
    h.rect(bx, by, 128, 54, "#fef3c7", "#b45309", 1.5, 6)
    h.rect(bx + 8, by + 8, 40, 26, "#0f172a", "#334155", 1, 3)
    h.add(f'<polyline points="{bx+12},{by+26} {bx+20},{by+26} {bx+20},{by+14} {bx+30},{by+14} {bx+30},{by+26} {bx+38},{by+26} {bx+38},{by+14} {bx+44},{by+14}" fill="none" stroke="#22c55e" stroke-width="2"/>')
    h.txt(bx + 56, by + 22, modelo, 12, TXT, "start", "bold")
    h.txt(bx + 56, by + 38, f"{canal} · sonda ×10", 11, MUTE)
    if clip_x is not None:
        h.cable([(clip_x, by + 54), (clip_x, clip_y)], C_GND, 3)
        h.add(f'<polygon points="{clip_x-7},{clip_y-4} {clip_x+7},{clip_y-4} {clip_x},{clip_y-17}" fill="#111" stroke="#fff" stroke-width="1"/>')
        h.txt(clip_x + 12, by + 70, "pinza a GND", 11, MUTE, "start")
    return by + 54


def fuente(h, x, y, etq="3,3 V"):
    """Fuente: borne + arriba y borne - abajo, para que ningun cable atraviese su titulo. Devuelve los puntos de salida (+ arriba, - abajo)."""
    h.rect(x, y, 110, 70, "#e2e8f0", "#64748b", 1.5, 6)
    h.txt(x + 55, y + 30, "Alimentación", 12, TXT, "middle", "bold")
    h.txt(x + 55, y + 47, etq, 12, TXT, "middle", "bold")
    h.rect(x + 41, y - 8, 28, 16, "#fff", "#94a3b8", 1, 3)
    h.rect(x + 41, y + 62, 28, 16, "#fff", "#94a3b8", 1, 3)
    h.txt(x + 55, y + 5, "+", 15, C_VDD, "middle", "bold")
    h.txt(x + 55, y + 75, "−", 15, C_GND, "middle", "bold")
    return (x + 55, y - 8), (x + 55, y + 78)


def modulo_usb(h, x, y, pins, espejo=False):
    """Adaptador USB-serie tipo CP210x: placa azul, conector USB y cabecera. pins: lista de (nombre, color) de arriba abajo, 22 px entre cada uno.
    Devuelve la y de cada pin. Normal: las patas de la cabecera salen por la izquierda (x - 6). espejo=True: por la derecha (x + 136), para un
    adaptador a la izquierda del chip."""
    alto = 22 * len(pins) + 28
    sg = -1 if espejo else 1
    f = (lambda dx, w=0: x + 130 - dx - w) if espejo else (lambda dx, w=0: x + dx)       # posicion x de un elemento de ancho w que en el normal esta en x+dx
    h.rect(x, y - 22, 130, alto, "url(#pcb)", "#172554", 1.5, 6)
    h.rect(f(100, 26), y - 14, 26, alto - 16, "url(#metal)", "#6b7280", 1, 2)
    xu = f(113)
    h.add(f'<text x="{xu}" y="{y - 14 + (alto - 16) / 2}" font-size="11" fill="#374151" font-weight="bold" text-anchor="middle" {FONT} transform="rotate(90 {xu} {y - 14 + (alto - 16) / 2})">USB</text>')
    h.rect(f(40, 34), y + 4, 34, 34, "#0b1120", "#334155", 1, 2)
    h.txt(f(57), y + 25, "CP210x", 8, "#94a3b8", "middle")
    ys = []
    for i, (nombre, color) in enumerate(pins):
        yy = y + i * 22
        ys.append(yy)
        h.rect(f(-6, 10), yy - 4, 10, 8, "#facc15", "#a16207", 0.8, 1.5)
        h.rect(f(8, 26), yy - 8, 26, 16, color, "none", 0, 8)
        h.txt(f(21), yy + 4, nombre, 10, "#fff", "middle", "bold")
    h.txt(x + 65, y + alto - 4, "adaptador USB-serie", 11, MUTE, "middle")
    return ys


def potenciometro_h(h, x, y, s, etq="Potenciómetro 10 kΩ"):
    """Trimmer azul con las tres patas hacia el chip (s = -1: el chip queda a su derecha). Devuelve la x de las puntas de las patas."""
    h.rect(x - 18, y - 18, 36, 36, "#2563eb", "#1e3a8a", 1.2, 4)
    h.circ(x, y, 12, "url(#oro)", "#92400e", 1.2)
    h.linea(x - 6, y + 6, x + 6, y - 6, "#78350f", 2.5)
    xt = x - s * 36
    for dy in (-12, 0, 12):
        h.linea(x - s * 18, y + dy, xt, y + dy, "#9ca3af", 3)
    # el rotulo va al lado contrario al chip, para que no lo crucen los cables de las patas
    ancla, xt_txt = ("end", x + 24) if s < 0 else ("start", x - 24)
    partes = etq.split(" ", 1)
    h.txt(xt_txt, y - 2, partes[0], 11, MUTE, ancla)
    h.txt(xt_txt, y + 12, partes[1] if len(partes) > 1 else "", 11, MUTE, ancla)
    return xt


def cristal_hc49(h, x, y, s=1, etq="Cristal 4 MHz"):
    """Cristal HC-49 de pie: lata metalica ovalada y dos patas (a y-11 e y+11) que miran al chip. x es el borde de las patas; s = lado hacia
    el que queda la lata (s=1: a la derecha de las patas; s=-1: a la izquierda)."""
    x_lata = x + 8 if s > 0 else x - 38
    h.rect(x_lata, y - 24, 30, 48, "url(#metal)", "#6b7280", 1.2, 14)
    h.rect(x_lata + 7, y - 14, 16, 28, "#e5e7eb", "#9ca3af", 0.8, 8)
    for dy in (-11, 11):
        h.linea(x, y + dy, x + s * 10, y + dy, "#9ca3af", 3)
    h.txt(x_lata + 15, y + 3, "4M", 8, "#374151", "middle", "bold")
    h.txt(x_lata + 15, y + 40, etq, 11, MUTE, "middle")


def caja_bus(h, x, y, ancho, titulo, l1, l2, s=1):
    """Caja de un grupo de piezas iguales (8 LED, 8 interruptores): titulo y dos lineas. x es el borde pegado al chip; centro vertical en y."""
    x0 = x if s > 0 else x - ancho
    h.rect(x0, y - 34, ancho, 68, "#f8fafc", "#475569", 1.5, 6)
    h.txt(x0 + ancho / 2, y - 12, titulo, 12.5, TXT, "middle", "bold")
    h.txt(x0 + ancho / 2, y + 6, l1, 11, MUTE, "middle")
    h.txt(x0 + ancho / 2, y + 22, l2, 11, MUTE, "middle")
    return x0 + ancho / 2


def marca_bus(h, x, y, color, n="8"):
    """La marca «8» sobre un cable grueso: un solo trazo que lleva ocho hilos."""
    h.linea(x - 4, y + 8, x + 4, y - 8, color, 2)
    h.txt(x, y - 12, n, 11, MUTE, "middle")


def caja_i2c(h, x, y, ancho, nombre, direccion):
    """Dispositivo I2C (PCF8574 u otro) visto como placa: titulo, direccion y patas SCL/SDA/VDD/GND. x,y = esquina superior izquierda. Devuelve las
    coordenadas de sus patas: {'scl': (x, y), 'sda': (x, y), 'vdd': (x, y), 'gnd': (x, y)} (SCL y VDD a la izquierda; SDA y GND a la derecha)."""
    alto = 112
    h.rect(x, y, ancho, alto, "#1e3a8a", "#172554", 1.5, 6)
    h.rect(x + ancho / 2 - 22, y + 24, 44, 52, "#0b1120", "#334155", 1, 2)
    h.txt(x + ancho / 2, y + 54, nombre, 8.5, "#94a3b8", "middle", "bold")
    h.txt(x + ancho / 2, y + 16, f"{nombre} · {direccion}", 11.5, "#bfdbfe", "middle", "bold")
    pins = {"scl": (x, y + 34, C_SIG, "SCL", -1), "vdd": (x, y + 78, C_VDD, "VDD", -1), "sda": (x + ancho, y + 34, C_TX, "SDA", 1), "gnd": (x + ancho, y + 78, C_GND, "GND", 1)}
    out = {}
    for k, (px, py, color, txt, lado) in pins.items():
        h.rect(px - 5 + (0 if lado < 0 else 0), py - 4, 10, 8, "#facc15", "#a16207", 0.8, 1.5)
        h.rect(px + (6 if lado < 0 else -42), py - 8, 36, 16, color, "none", 0, 8)
        h.txt(px + (24 if lado < 0 else -24), py + 4, txt, 10, "#fff", "middle", "bold")
        out[k] = (px, py)
    h.txt(x + ancho / 2, y + alto - 8, "A0, A1, A2 y las P0-P7 según la prueba", 8.5, "#bfdbfe", "middle")
    return out
