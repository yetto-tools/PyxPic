"""Motor de montaje: describes QUE se conecta a cada pata y el motor dibuja el chip o la placa, los cables de colores por carriles, las piezas,
la tabla «pata -> que es -> a donde va» y los pasos.

    m = Montaje("T01-led", pic, "T01 · Parpadeo", "PDIP40 · INTOSC 4 MHz", fuente="externa")
    m.pullup(1)                      # 10 kΩ de MCLR a VDD
    m.vdd(11, 32); m.gnd(12, 31)     # todas las patas de alimentacion
    m.led(19, sonda=True)            # RD0 -> 330 Ω -> LED -> GND, con la sonda del osciloscopio
    m.pasos = [...]; m.avisos = [...]
    m.guardar("salida")

Bloques: vdd, gnd, pullup, led, pulsador, usb_serie, cristal, sonda, pot, bus_led, bus_sw, i2c, externo.
Disposicion: rieles VDD (rojo, arriba) y GND (oscuro, abajo); cada cable sale del borde exterior de su pastilla, corre por un carril vertical
y llega al riel. Las cadenas (resistencia -> LED -> tierra) van en horizontal por la fila de su pata. Los cruces se leen como puentes (halo blanco).
"""
import os
import textwrap

from . import datos as D
from . import piezas as P
from . import placas
from .hoja import C_ESP, C_GND, C_OUT, C_RESET, C_RX, C_SIG, C_TX, C_VDD, MONO, MUTE, TXT, Hoja

CH = 194          # de la pastilla al final de una cadena resistencia -> LED
CARRIL = 30       # separacion entre carriles verticales
BUS_ARRIBA = 34
COLOR = {"vdd": C_VDD, "gnd": C_GND, "pullup": C_RESET, "led": C_OUT, "pulsador": C_SIG, "usb": C_TX, "cristal": C_ESP, "sonda": C_OUT, "pot": C_ESP,
         "bus_led": C_OUT, "bus_sw": C_SIG, "i2c": C_SIG, "externo": C_SIG}
ANCHO_LADO = {"led": CH, "pulsador": CH, "pot": CH, "bus_led": 245, "bus_sw": 245, "cristal": 215, "externo": 330, "usb": 230, "sonda": 150}


class Montaje:
    def __init__(self, id_, d, titulo, subtitulo, fuente="externa", etq_fuente="3,3 V"):
        """fuente: «externa» (se dibuja una fuente y un condensador de desacoplo) o «modulo» (la placa se alimenta por USB y sus pines 3V3/GND son los rieles)."""
        self.id, self.d, self.titulo, self.subtitulo, self.fuente, self.etq_fuente = id_, d, titulo, subtitulo, fuente, etq_fuente
        self.items, self.pasos, self.avisos, self.extra_tabla = [], [], [], []

    # ---- descripcion
    def _n(self, pin):
        return D.pin(self.d, pin)["n"]

    def vdd(self, *pines):
        for p in pines:
            self.items.append(dict(k="vdd", n=self._n(p)))

    def gnd(self, *pines):
        for p in pines:
            self.items.append(dict(k="gnd", n=self._n(p)))

    def pullup(self, pin, valor="10k"):
        self.items.append(dict(k="pullup", n=self._n(pin), v=valor))

    def led(self, pin, valor="330", sonda=False, canal="CH1"):
        self.items.append(dict(k="led", n=self._n(pin), v=valor, sonda=sonda, canal=canal))

    def pulsador(self, pin, pullup_interno=True, pullup="10k"):
        """Pulsador de la pata a GND. Con pullup_interno=False lleva una resistencia externa (por defecto 10 kΩ) a VDD."""
        self.items.append(dict(k="pulsador", n=self._n(pin), interno=pullup_interno, v=pullup))

    def usb_serie(self, tx, rx=None, dy=0):
        """Adaptador USB-serie: TX del chip a RXD y, si se indica rx, RX del chip desde TXD (sin rx solo se dibuja el TX).
        dy baja la placa del adaptador esos pixeles (para que no tape un cable que pasa junto a las patas)."""
        self.items.append(dict(k="usb", n=self._n(tx), rx=self._n(rx) if rx is not None else None, dy=dy))

    def cristal(self, osc1, osc2):
        """Cristal de 4 MHz entre dos patas contiguas (OSC1/OSC2) con dos condensadores de 22 pF a GND."""
        a, b = sorted((self._n(osc1), self._n(osc2)))
        self.items.append(dict(k="cristal", n=a, b=b))

    def sonda(self, pin, canal="CH1", etq=""):
        """Solo la sonda del osciloscopio en una pata (p. ej. la salida del PWM)."""
        self.items.append(dict(k="sonda", n=self._n(pin), canal=canal, etq=etq))

    def pot(self, pin):
        """Potenciometro de 10 kΩ: extremos a VDD y GND, cursor a la pata."""
        self.items.append(dict(k="pot", n=self._n(pin)))

    def bus_led(self, pines, etq, rango="", titulo="N × (330 Ω + LED)", l1="cada resistencia a su LED", l2="y cada LED a GND"):
        """Un puerto con un LED por pin. pines: todas sus patas (pueden estar a los dos lados del chip: se dibuja una caja por lado); etq: el nombre
        corto del puerto para la tabla (p. ej. «PORTD») y rango: sus pines (p. ej. «19-22, 27-30»)."""
        ns = [self._n(p) for p in pines]
        self.items.append(dict(k="bus_led", n=ns[0], pines=ns, etq=etq, rango=rango, titulo=titulo.replace("N", str(len(ns)), 1), l1=l1, l2=l2))

    def bus_sw(self, pines, etq, rango="", titulo="N interruptores DIP", l1="cada uno a GND y con", l2="10 kΩ a VDD (una por pin)"):
        ns = [self._n(p) for p in pines]
        self.items.append(dict(k="bus_sw", n=ns[0], pines=ns, etq=etq, rango=rango, titulo=titulo.replace("N", str(len(ns)), 1), l1=l1, l2=l2))

    def i2c(self, scl, sda, nombre="PCF8574", direccion="0x20", pullup="4k7"):
        """Bus I2C con un dispositivo debajo del chip; las dos lineas llevan su resistencia a VDD. SCL y SDA pueden estar en lados distintos."""
        self.items.append(dict(k="i2c", n=self._n(scl), sda=self._n(sda), nombre=nombre, dir=direccion, v=pullup))

    def externo(self, pin, destino, destino2="", caja="adaptador de nivel", caja2="(si 3,3 V ≠ 5 V)", sonda=True, canal="CH1"):
        """Una pata que viene de OTRO circuito (p. ej. el generador de pulsos): sonda, caja opcional y el nombre de su origen."""
        self.items.append(dict(k="externo", n=self._n(pin), destino=destino, destino2=destino2, caja=caja, caja2=caja2, sonda=sonda, canal=canal))

    # ---- geometria
    def _lado(self, n):
        return D.posicion(self.d, D.pin(self.d, n))[0]

    def _numerado(self):
        """En un DIP y en el Pico los numeros de pata son los reales; en el ESP32 y el NodeMCU el dibujo solo usa los nombres impresos en la placa."""
        return self.d["tipo"] == "dip" or bool(self.d.get("numerar"))

    def _nombre(self, n):
        p = D.pin(self.d, n)
        return "MCLR" if "MCLR" in p["funciones"] else p["nombre"]

    def _etq(self, n):
        return f"{n} {self._nombre(n)}" if self._numerado() else self._nombre(n)

    def _pill(self, it):
        return COLOR[it["k"]], it.get("texto") or self._etq(it["n"])

    def _lados_de(self, it):
        """Los lados del chip a los que llega un bloque (los buses y el I2C pueden tocar los dos)."""
        if it["k"] in ("bus_led", "bus_sw"):
            return {self._lado(n) for n in it["pines"]}
        if it["k"] == "i2c":
            return {self._lado(it["n"]), self._lado(it["sda"])}
        return {self._lado(it["n"])}

    def _pines_de(self, it):
        """Todas las patas que usa un bloque (para las pastillas): (n, color, texto)."""
        k = it["k"]
        if k == "usb":
            return [(it["n"], C_TX, self._etq(it["n"]))] + ([(it["rx"], C_RX, self._etq(it["rx"]))] if it["rx"] is not None else [])
        if k in ("bus_led", "bus_sw"):
            return [(n, COLOR[k], self._etq(n)) for n in it["pines"]]
        if k == "cristal":
            return [(it["n"], C_ESP, self._etq(it["n"])), (it["b"], C_ESP, self._etq(it["b"]))]
        if k == "i2c":
            return [(it["n"], C_SIG, self._etq(it["n"])), (it["sda"], C_TX, self._etq(it["sda"]))]
        c, t = self._pill(it)
        return [(it["n"], c, t)]

    def dibujar(self):
        d = self.d
        modulo = d["tipo"] == "modulo"
        usados = {}
        for it in self.items:
            for n, c, t in self._pines_de(it):
                usados[n] = (c, t)
        lados = {"izq": [], "der": []}
        for it in self.items:
            for l in self._lados_de(it):
                lados[l].append(it)
        i2cs = [i for i in self.items if i["k"] == "i2c"]

        def carriles(lado):
            c = sum(1 for i in lados[lado] if i["k"] in ("vdd", "pullup", "gnd") and self._lado(i["n"]) == lado)
            for i in i2cs:
                c += (self._lado(i["n"]) == lado) + (self._lado(i["sda"]) == lado) + (lado == "izq")  # un carril por linea y uno para VDD del dispositivo
            return c
        ext = {}
        for l in ("izq", "der"):
            req = max([ANCHO_LADO.get(i["k"], 0) for i in lados[l]] + [0])
            ext[l] = req + CARRIL * (carriles(l) + 1) + 90
        if self.fuente == "externa":
            ext["der"] += 170
        pw = 82 if not modulo else (96 if d.get("numerar") else 78)
        cw = 170 if modulo else 120
        cx = 20 + ext["izq"] + pw + 14 + cw / 2
        ancho = int(cx + cw / 2 + 14 + pw + ext["der"] + 20)
        TOP = 70
        h = Hoja(10, 10, "", "")
        g = placas.dibujar(h, d, cx, TOP, usados)  # geometria de prueba
        bajo = g["bottom"]
        for it in self.items:
            if (it["k"] == "led" and it["sonda"]) or it["k"] == "sonda" or (it["k"] == "externo" and it["sonda"]):
                bajo = max(bajo, g["y"][it["n"]] + 46 + 54 + 18)
            if it["k"] == "cristal":
                bajo = max(bajo, g["y"][it["b"]] + 90)
            if it["k"] == "usb":
                yrx = g["y"][it["rx"]] if it["rx"] is not None else g["y"][it["n"]] - 22
                bajo = max(bajo, (g["y"][it["n"]] + yrx) / 2 - 33 + it.get("dy", 0) + 22 * 4 + 28 + 14)
        y_i2c = None
        if i2cs:
            y_i2c = g["bottom"] + 70
            bajo = max(bajo, y_i2c + 112)
        bus_abajo = bajo + 46
        alto_diag = bus_abajo + 60
        # ---- hoja real
        h = Hoja(ancho, alto_diag, self.titulo, self.subtitulo)
        usa_vdd = self.fuente == "externa" or any(i["k"] in ("vdd", "pullup", "usb", "pot", "bus_sw", "i2c") or (i["k"] == "pulsador" and not i["interno"]) for i in self.items)
        if usa_vdd:
            h.rect(30, BUS_ARRIBA - 3, ancho - 60, 7, C_VDD, "none", 0, 3)
            h.txt(36, BUS_ARRIBA - 12, "Riel VDD (" + ("+3,3 V de la placa" if self.fuente == "modulo" else self.etq_fuente) + ")", 12, C_VDD, "start", "bold")
        h.rect(30, bus_abajo - 3, ancho - 60, 7, C_GND, "none", 0, 3)
        h.txt(36, bus_abajo + 24, "Riel GND (0 V)", 12, C_GND, "start", "bold")
        g = placas.dibujar(h, d, cx, TOP, usados)
        Y = g["y"]
        xo = {"izq": g["izq"], "der": g["der"]}
        sg = {"izq": -1, "der": 1}
        ctx = dict(Y=Y, xo=xo, sg=sg, bus_abajo=bus_abajo, g=g, cx=cx, ancho=ancho, y_i2c=y_i2c, lane={})
        # carriles verticales: tras el ancho de las cadenas de cada lado; los que suben (VDD), mas cerca; los que bajan (GND), mas lejos
        for l in ("izq", "der"):
            req = max([ANCHO_LADO.get(i["k"], 0) for i in lados[l]] + [0])
            base = xo[l] + sg[l] * ((req + 6) if req else 0)
            its = lados[l]
            ups = sorted([i for i in its if i["k"] in ("vdd", "pullup") and self._lado(i["n"]) == l], key=lambda i: -Y[i["n"]])
            downs = sorted([i for i in its if i["k"] == "gnd" and self._lado(i["n"]) == l], key=lambda i: Y[i["n"]])
            k = 1
            for i in ups + downs:
                ctx["lane"][id(i)] = base + sg[l] * CARRIL * k
                k += 1
            for i in i2cs:
                for tag, n in (("scl", i["n"]), ("sda", i["sda"])):
                    if self._lado(n) == l:
                        ctx["lane"][(id(i), tag)] = base + sg[l] * CARRIL * k
                        k += 1
                if l == "izq":
                    ctx["lane"][(id(i), "vdd")] = base + sg[l] * CARRIL * k
                    k += 1
        for it in self.items:
            getattr(self, "_dib_" + it["k"])(h, it, ctx)
        if self.fuente == "externa":
            xs = ancho - 130
            (px, py), (nx, ny) = P.fuente(h, xs - 55, (BUS_ARRIBA + bus_abajo) / 2 - 20, self.etq_fuente)
            h.cable([(px, py), (px, BUS_ARRIBA)], C_VDD)
            h.cable([(nx, ny), (nx, bus_abajo)], C_GND)
            h.nodo(px, BUS_ARRIBA, C_VDD)
            h.nodo(nx, bus_abajo, C_GND)
            xc = xs - 120
            ym = (BUS_ARRIBA + bus_abajo) / 2
            h.cable([(xc, BUS_ARRIBA), (xc, ym - 30)], C_VDD)
            h.cable([(xc, ym + 30), (xc, bus_abajo)], C_GND)
            h.nodo(xc, BUS_ARRIBA, C_VDD)
            h.nodo(xc, bus_abajo, C_GND)
            P.condensador(h, xc, ym, "100 nF")
        h.txt(34, alto_diag - 8, "Vista desde arriba. " + ("Muesca y punto amarillo = pin 1 (arriba a la izquierda)." if d["tipo"] == "dip" else "USB " + d["dibujo"]["usb"] + "."), 11.5, MUTE)
        return h, ancho, alto_diag

    # ---- cada bloque
    def _geo(self, it, ctx):
        n = it["n"]
        l = self._lado(n)
        return ctx["Y"][n], ctx["xo"][l], ctx["sg"][l], l

    def _dib_vdd(self, h, it, ctx):
        y, x0, s, l = self._geo(it, ctx)
        x = ctx["lane"][id(it)]
        h.cable([(x0, y), (x, y), (x, BUS_ARRIBA)], C_VDD)
        h.nodo(x, BUS_ARRIBA, C_VDD)

    def _dib_gnd(self, h, it, ctx):
        y, x0, s, l = self._geo(it, ctx)
        x = ctx["lane"][id(it)]
        h.cable([(x0, y), (x, y), (x, ctx["bus_abajo"])], C_GND)
        h.nodo(x, ctx["bus_abajo"], C_GND)

    def _dib_pullup(self, h, it, ctx):
        y, x0, s, l = self._geo(it, ctx)
        x = ctx["lane"][id(it)]
        h.cable([(x0, y), (x, y), (x, BUS_ARRIBA)], C_RESET)
        P.resistencia(h, x, min((BUS_ARRIBA + y) / 2, 64), it["v"], True, etq_pos="izq" if s < 0 else "der")
        h.nodo(x, BUS_ARRIBA, C_VDD)

    def _dib_led(self, h, it, ctx):
        y, x0, s, l = self._geo(it, ctx)
        x_fin = x0 + s * CH
        xj, xr, xl = x0 + s * 24, x0 + s * 74, x0 + s * 144
        # señal (color de la funcion) hasta el anodo; desde el catodo el cable es de tierra
        h.cable([(x0, y), (xl - s * 36, y)], C_OUT)
        h.cable([(xl + s * 26, y), (x_fin, y), (x_fin, ctx["bus_abajo"])], C_GND)
        h.nodo(x_fin, ctx["bus_abajo"], C_GND)
        P.resistencia(h, xr, y, it["v"], etq_pos="abajo")
        P.led(h, xl, y, "LED", espejo=(s > 0))
        if it["sonda"]:
            h.nodo(xj, y, C_OUT)
            P.sonda(h, xj, y, it["canal"], x_fin - s * 32, ctx["bus_abajo"], lado=s)

    def _dib_pulsador(self, h, it, ctx):
        y, x0, s, l = self._geo(it, ctx)
        xb, x_fin = x0 + s * 80, x0 + s * CH
        h.cable([(x0, y), (xb - s * 22, y)], C_SIG)
        h.cable([(xb + s * 22, y), (x_fin, y), (x_fin, ctx["bus_abajo"])], C_GND)
        P.pulsador(h, xb, y, "")
        h.nodo(x_fin, ctx["bus_abajo"], C_GND)
        # rotulos encima del pulsador: debajo suelen pasar los cables de las patas vecinas
        h.txt(xb, y - 38, "Pulsador", 11, MUTE, "middle")
        h.txt(xb, y - 26, "pull-up interna" if it["interno"] else "pull-up externa", 10.5, MUTE, "middle")
        if not it["interno"]:
            xj = x0 + s * 34
            cy = max(y - 60, BUS_ARRIBA + 36)
            h.cable([(xj, y), (xj, BUS_ARRIBA)], C_RESET)
            P.resistencia(h, xj, cy, it["v"], True, etq_pos="izq" if s < 0 else "der")
            h.nodo(xj, y, C_SIG)
            h.nodo(xj, BUS_ARRIBA, C_VDD)

    def _dib_usb(self, h, it, ctx):
        Y, xo, sg = ctx["Y"], ctx["xo"], ctx["sg"]
        lado = self._lado(it["n"])
        s = sg[lado]
        ytx = Y[it["n"]]
        yrx = Y[it["rx"]] if it["rx"] is not None else ytx - 22
        ym = (ytx + yrx) / 2 - 33 + it.get("dy", 0)
        mx = xo[lado] + s * 150 if s > 0 else xo[lado] - 150 - 130
        ys = P.modulo_usb(h, mx, ym, [("3V3", C_VDD), ("TXD", C_RX), ("RXD", C_TX), ("GND", C_GND)], espejo=(s < 0))
        borde = mx - 6 if s > 0 else mx + 136
        # TX del chip -> RXD ; RX del chip <- TXD
        h.cable([(xo[lado], ytx), (xo[lado] + s * 40, ytx), (xo[lado] + s * 40, ys[2]), (borde, ys[2])], C_TX)
        if it["rx"] is not None:
            h.cable([(xo[lado], yrx), (xo[lado] + s * 70, yrx), (xo[lado] + s * 70, ys[1]), (borde, ys[1])], C_RX)
        x3 = xo[lado] + s * 110
        h.cable([(borde, ys[0]), (x3, ys[0]), (x3, BUS_ARRIBA)], C_VDD)
        h.nodo(x3, BUS_ARRIBA, C_VDD)
        xg = xo[lado] + s * 130
        h.cable([(borde, ys[3]), (xg, ys[3]), (xg, ctx["bus_abajo"])], C_GND)
        h.nodo(xg, ctx["bus_abajo"], C_GND)

    def _dib_cristal(self, h, it, ctx):
        Y, xo, sg = ctx["Y"], ctx["xo"], ctx["sg"]
        l = self._lado(it["n"])
        s, x0 = sg[l], xo[l]
        ya, yb = Y[it["n"]], Y[it["b"]]
        ym = (ya + yb) / 2
        xl = x0 + s * 62                                   # borde de las patas del cristal
        h.cable([(x0, ya), (xl, ya)], C_ESP)
        h.cable([(x0, yb), (xl, yb)], C_ESP)
        P.cristal_hc49(h, xl, ym, s)
        bus = ctx["bus_abajo"]
        # condensador de OSC2 (el de abajo): sale por debajo y baja por el carril cercano; el de OSC1, por arriba y por el carril lejano
        xnb, xna = x0 + s * 30, x0 + s * 30
        xcb, xca = xl + s * 60, xl + s * 92
        h.cable([(xnb, yb), (xnb, yb + 34), (xcb, yb + 34), (xcb, bus)], C_ESP)
        h.cable([(xna, ya), (xna, ya - 26), (xca, ya - 26), (xca, bus)], C_ESP)
        ycap = max(yb + 84, bus - 52)        # abajo, junto al riel: asi los cables de otras patas no los atraviesan
        P.condensador(h, xcb, ycap, "", "22p")
        P.condensador(h, xca, ycap, "", "22p")
        h.nodo(xnb, yb, C_ESP)
        h.nodo(xna, ya, C_ESP)
        h.nodo(xcb, bus, C_GND)
        h.nodo(xca, bus, C_GND)
        h.txt((xcb + xca) / 2, ycap + 32, "2 × 22 pF", 11, MUTE, "middle")

    def _dib_sonda(self, h, it, ctx):
        y, x0, s, l = self._geo(it, ctx)
        xj, xf = x0 + s * 40, x0 + s * 130
        h.cable([(x0, y), (xf, y)], C_OUT)
        h.nodo(xj, y, C_OUT)
        P.sonda(h, xj, y, it["canal"], xj + s * 70, ctx["bus_abajo"], lado=s)
        if it["etq"]:
            h.txt(xf + s * 8, y + 4, it["etq"], 11.5, MUTE, "start" if s > 0 else "end")

    def _dib_pot(self, h, it, ctx):
        y, x0, s, l = self._geo(it, ctx)
        xp = x0 + s * 110
        xt = P.potenciometro_h(h, xp, y, s)
        h.cable([(x0, y), (xt, y)], C_ESP)
        h.cable([(xt, y - 12), (xt, BUS_ARRIBA)], C_VDD)
        h.cable([(xt, y + 12), (xt, ctx["bus_abajo"])], C_GND)
        h.nodo(xt, BUS_ARRIBA, C_VDD)
        h.nodo(xt, ctx["bus_abajo"], C_GND)

    def _bus(self, h, it, ctx, color):
        """Un haz de cables por lado: cada pata baja a una barra vertical y de ahi un cable grueso va a la caja de ese lado.
        Devuelve [(s, xc, y_caja, x_borde_exterior)] de las cajas dibujadas."""
        Y, xo, sg = ctx["Y"], ctx["xo"], ctx["sg"]
        cajas = []
        for l in ("izq", "der"):
            ns = [n for n in it["pines"] if self._lado(n) == l]
            if not ns:
                continue
            s, x0 = sg[l], xo[l]
            ys = [Y[n] for n in ns]
            xb = x0 + s * 34
            for y in ys:
                h.cable([(x0, y), (xb, y)], color, 3)
            if len(ys) > 1:
                h.cable([(xb, min(ys)), (xb, max(ys))], color, 5)
            ym = (min(ys) + max(ys)) / 2
            h.cable([(xb, ym), (xb + s * 22, ym)], color, 7)
            P.marca_bus(h, xb + s * 11, ym, color, str(len(ns)))
            titulo = it["titulo"] if len(it["pines"]) == len(ns) else it["titulo"].replace(str(len(it["pines"])), str(len(ns)), 1)
            xc = P.caja_bus(h, xb + s * 22, ym, 190, titulo, it["l1"], it["l2"], s)
            cajas.append((s, xc, ym, xb + s * 22 + s * 190))
        return cajas

    def _dib_bus_led(self, h, it, ctx):
        """Un puerto con un LED por pin: cada pata lleva su resistencia de 330 Ω y su LED, y todos los catodos van a una tierra comun
        (una barra vertical con un nodo por LED que baja al riel de GND). Una fila por pin, a la altura de su pata y a escala 0,7: las patas
        de un DIP estan a 22 px y a tamaño real los LED se pisarian."""
        Y, xo, sg = ctx["Y"], ctx["xo"], ctx["sg"]
        k = 0.7
        for l in ("izq", "der"):
            ns = [n for n in it["pines"] if self._lado(n) == l]
            if not ns:
                continue
            s, x0 = sg[l], xo[l]
            xr, xl, xk, xg = x0 + s * 44, x0 + s * 104, x0 + s * 140, x0 + s * 156   # en coordenadas de la fila (antes de la escala)
            ys = sorted(Y[n] for n in ns)
            for y in ys:
                h.add(f'<g transform="translate({x0:.1f} {y:.1f}) scale({k}) translate({-x0:.1f} {-y:.1f})">')
                h.cable([(x0, y), (xr - s * 34, y)], C_OUT)
                h.cable([(xr + s * 34, y), (xl - s * 26, y)], C_OUT)
                P.resistencia(h, xr, y, "330", etq=False)
                P.led(h, xl, y, "", espejo=(s > 0))
                h.cable([(xk, y), (xg, y)], C_GND)
                h.nodo(xg, y, C_GND)
                h.add("</g>")
            xb = x0 + (xg - x0) * k        # la barra de tierra, ya a escala
            h.cable([(xb, ys[0]), (xb, ctx["bus_abajo"])], C_GND, 4)
            h.nodo(xb, ctx["bus_abajo"], C_GND)
            xc = x0 + s * k * 74
            h.txt(xc, ys[-1] + 28, f"{len(ns)} × (330 Ω + LED)", 11, TXT, "middle", "bold")
            h.txt(xc, ys[-1] + 43, "cátodos a GND común", 10.5, MUTE, "middle")

    def _dib_bus_sw(self, h, it, ctx):
        for s, xc, ym, xext in self._bus(h, it, ctx, C_SIG):
            h.cable([(xc - 24, ym - 34), (xc - 24, BUS_ARRIBA)], C_VDD)
            h.nodo(xc - 24, BUS_ARRIBA, C_VDD)
            xg = xext + s * 16
            h.cable([(xext, ym), (xg, ym), (xg, ctx["bus_abajo"])], C_GND)
            h.nodo(xg, ctx["bus_abajo"], C_GND)

    def _dib_i2c(self, h, it, ctx):
        Y, xo, sg, g, cx = ctx["Y"], ctx["xo"], ctx["sg"], ctx["g"], ctx["cx"]
        ancho_caja = 340
        yb = ctx["y_i2c"]
        pat = P.caja_i2c(h, cx - ancho_caja / 2, yb, ancho_caja, it["nombre"], it["dir"])
        for tag, n, color in (("scl", it["n"], C_SIG), ("sda", it["sda"], C_TX)):
            l = self._lado(n)
            s, x0, y = sg[l], xo[l], Y[n]
            xl = ctx["lane"][(id(it), tag)]
            px, py = pat[tag]
            h.cable([(x0, y), (xl, y), (xl, py), (px, py)], color)
            # pull-up a VDD: sube desde el carril
            P.resistencia(h, xl, min(y - 48, y - 48), it["v"], True, etq_pos="izq" if s < 0 else "der")
            h.cable([(xl, y), (xl, BUS_ARRIBA)], C_RESET, 3)
            h.nodo(xl, y, color)
            h.nodo(xl, BUS_ARRIBA, C_VDD)
        # VDD y GND del dispositivo
        xv = ctx["lane"][(id(it), "vdd")]
        px, py = pat["vdd"]
        h.cable([(px, py), (xv, py), (xv, BUS_ARRIBA)], C_VDD)
        h.nodo(xv, BUS_ARRIBA, C_VDD)
        px, py = pat["gnd"]
        xgd = px + 40
        h.cable([(px, py), (xgd, py), (xgd, ctx["bus_abajo"])], C_GND)
        h.nodo(xgd, ctx["bus_abajo"], C_GND)

    def _dib_externo(self, h, it, ctx):
        y, x0, s, l = self._geo(it, ctx)
        X = lambda dx: x0 + s * dx
        h.cable([(x0, y), (X(130), y)], C_SIG)
        if it["sonda"]:
            h.nodo(X(12), y, C_SIG)
            P.sonda(h, X(12), y, it["canal"], X(12) + s * 80, ctx["bus_abajo"], lado=s)
        if it["caja"]:
            h.rect(X(130) - 150 if s < 0 else X(130), y - 26, 150, 52, "#f8fafc", "#475569", 1.5, 6)
            cxm = X(130) + s * 75
            h.txt(cxm, y - 5, it["caja"], 12, TXT, "middle", "bold")
            h.txt(cxm, y + 13, it["caja2"], 11, MUTE, "middle")
            h.cable([(X(280), y), (X(302), y)], C_SIG)
            xt = X(310)
        else:
            xt = X(138)
        h.txt(xt, y - 6, it["destino"], 12, TXT, "end" if s < 0 else "start", "bold")
        h.txt(xt, y + 10, it["destino2"], 12, MUTE, "end" if s < 0 else "start")

    # ---- tabla y pagina
    def _tabla(self):
        d = self.d
        filas = []

        def nom(n):
            p = D.pin(d, n)
            return f"MCLR ({p['nombre']})" if "MCLR" in p["funciones"] and p["nombre"] != "MCLR" else p["nombre"]

        def num(n):
            return str(n) if self._numerado() else D.pin(d, n)["nombre"]
        grupos = {}
        for it in self.items:
            grupos.setdefault(it["k"], []).append(it)
        for it in grupos.get("pullup", []):
            filas.append((num(it["n"]), C_RESET, nom(it["n"]), f"{P.ETIQUETA[it['v']]} a VDD"))
        if "vdd" in grupos:
            ns = [i["n"] for i in grupos["vdd"]]
            filas.append((" y ".join(num(n) for n in ns), C_VDD, "/".join(sorted({nom(n) for n in ns})), "riel rojo (VDD)"))
        if "gnd" in grupos:
            ns = [i["n"] for i in grupos["gnd"]]
            filas.append((" y ".join(num(n) for n in ns), C_GND, "/".join(sorted({nom(n) for n in ns})), "riel oscuro (GND)"))
        for it in grupos.get("cristal", []):
            filas.append((num(it["n"]) + " y " + num(it["b"]), C_ESP, f"{nom(it['n'])} y {nom(it['b'])}", "cristal de 4 MHz + 2 × 22 pF a GND"))
        for it in grupos.get("led", []):
            filas.append((num(it["n"]), C_OUT, nom(it["n"]) + " (salida)", f"{P.ETIQUETA[it['v']]} → LED → GND"))
        for it in grupos.get("pulsador", []):
            filas.append((num(it["n"]), C_SIG, nom(it["n"]) + " (entrada)", "pulsador a GND" + (" (pull-up interna)" if it["interno"] else f" ({P.ETIQUETA[it['v']]} a VDD)")))
        for it in grupos.get("pot", []):
            filas.append((num(it["n"]), C_ESP, nom(it["n"]) + " (analógica)", "cursor del potenciómetro de 10 kΩ"))
        for it in grupos.get("sonda", []):
            filas.append((num(it["n"]), C_OUT, nom(it["n"]), f"sonda {it['canal']} del osciloscopio"))
        for it in grupos.get("bus_led", []):
            filas.append((it["etq"], C_OUT, f"{len(it['pines'])} salidas" + (f" ({it['rango']})" if it["rango"] else ""), f"{len(it['pines'])} × (330 Ω + LED) → GND"))
        for it in grupos.get("bus_sw", []):
            filas.append((it["etq"], C_SIG, f"{len(it['pines'])} entradas" + (f" ({it['rango']})" if it["rango"] else ""), f"{len(it['pines'])} interruptores a GND (10 kΩ a VDD)"))
        for it in grupos.get("i2c", []):
            filas.append((num(it["n"]), C_SIG, nom(it["n"]) + " (SCL)", f"SCL del {it['nombre']}; {P.ETIQUETA[it['v']]} a VDD"))
            filas.append((num(it["sda"]), C_TX, nom(it["sda"]) + " (SDA)", f"SDA del {it['nombre']}; {P.ETIQUETA[it['v']]} a VDD"))
        for it in grupos.get("externo", []):
            filas.append((num(it["n"]), C_SIG, nom(it["n"]) + " (entrada)", (it["destino"] + " " + it["destino2"]).strip()))
        for it in grupos.get("usb", []):
            filas.append((num(it["n"]), C_TX, nom(it["n"]) + " (TX)", "RXD del adaptador"))
            if it["rx"] is not None:
                filas.append((num(it["rx"]), C_RX, nom(it["rx"]) + " (RX)", "TXD del adaptador"))
        return filas + self.extra_tabla

    def guardar(self, salida, ancho_pagina=1280):
        h, ancho_d, alto_d = self.dibujar()
        tabla = self._tabla()
        col_x = 24 + ancho_d + 28
        total = max(ancho_pagina, col_x + 470)
        col_w = total - col_x - 24
        lineas = []
        for i, p in enumerate(self.pasos, 1):
            lineas.append((i, textwrap.wrap(p, int(col_w / 6.3))))
        alto_col = 40 + 24 * len(tabla) + 40 + sum(18 * len(e) + 8 for _, e in lineas) + 40 + sum(18 * len(textwrap.wrap(a, int(col_w / 6.3))) + 6 for a in self.avisos) + 20
        alto = max(84 + alto_d + 24, 84 + alto_col + 24)
        pg = Hoja(total, alto, self.titulo, self.subtitulo)
        pg.txt(24, 38, self.titulo, 22, "#0f172a", "start", "bold")
        pg.txt(24, 62, self.subtitulo, 13.5, MUTE)
        pg.rect(24, 84, ancho_d, alto_d, "#ffffff", "#cbd5e1", 1, 8)
        pg.add('<g transform="translate(24 84)">' + "\n".join(h.o) + "</g>")
        y = 84
        pg.rect(col_x, y, col_w, 24 + 24 * len(tabla) + 6, "#ffffff", "#cbd5e1", 1, 8)
        pg.txt(col_x + 12, y + 20, "Pata", 12, MUTE, "start", "bold")
        pg.txt(col_x + 92, y + 20, "Qué es", 12, MUTE, "start", "bold")
        pg.txt(col_x + 92 + (col_w - 92) * 0.42, y + 20, "A dónde va", 12, MUTE, "start", "bold")
        for i, (pata, color, que, adonde) in enumerate(tabla):
            yy = y + 24 + 22 + 24 * i - 6
            pg.txt(col_x + 12, yy, pata, 12.5, color, "start", "bold", MONO)
            pg.txt(col_x + 92, yy, que, 12.5, TXT)
            pg.txt(col_x + 92 + (col_w - 92) * 0.42, yy, adonde, 12.5, TXT)
        y += 24 + 24 * len(tabla) + 28
        pg.txt(col_x + 4, y, "Para armarlo", 14, "#0f172a", "start", "bold")
        y += 12
        for i, env in lineas:
            for k, t in enumerate(env):
                pg.txt(col_x + (4 if k == 0 else 20), y + 16 + 18 * k, (f"{i}. " if k == 0 else "") + t, 12.5, TXT)
            y += 18 * len(env) + 8
        y += 16
        for a in self.avisos:
            env = textwrap.wrap(a, int(col_w / 6.3))
            for k, t in enumerate(env):
                pg.txt(col_x + 4, y + 14 + 18 * k, ("⚠ " if k == 0 else "   ") + t, 12.5, "#b91c1c")
            y += 18 * len(env) + 6
        os.makedirs(salida, exist_ok=True)
        ruta = os.path.join(salida, f"{self.id}.svg")
        with open(ruta, "w", encoding="utf-8", newline="\n") as f:
            f.write(pg.svg())
        return ruta
