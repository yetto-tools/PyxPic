#!/usr/bin/env python3
"""Diagrama de montaje del reloj PIC12F675 + TM1637 de cuatro digitos (programa en C para XC8, oscilador interno de 4 MHz).

    DIAGRAMAS_SKILL=RUTA/skills/diagramas-pictoricos/scripts python hardware/diagramas/generar_reloj.py

Mismo estilo que las demas figuras de esta carpeta (skill «diagramas-pictoricos»). El modulo TM1637 se dibuja en vectores.
Lo importante del montaje:
  - CLK (GP5) y DIO (GP4) son salidas activas del PIC: no llevan pull-up.
  - GP3 no tiene pull-up interno: el boton de HORAS necesita una resistencia de 10 kOhm a +5 V. Sin ella las horas cambian solas.
  - GP2 usa su pull-up interno (WPU): el boton de MINUTOS va directo a GND.
"""
import os
import sys
import xml.etree.ElementTree as ET

AQUI = os.path.dirname(os.path.abspath(__file__))


def _buscar_skill():
    candidatos = [os.environ.get("DIAGRAMAS_SKILL"), os.path.join(os.path.expanduser("~"), ".claude", "skills", "diagramas-pictoricos", "scripts"),
                  os.path.join(AQUI, "..", "..", ".claude", "skills", "diagramas-pictoricos", "scripts")]
    for c in candidatos:
        if c and os.path.isdir(os.path.join(c, "diagramas")):
            return os.path.abspath(c)
    sys.exit("No encuentro la skill diagramas-pictoricos: indica DIAGRAMAS_SKILL=RUTA/skills/diagramas-pictoricos/scripts")


sys.path.insert(0, _buscar_skill())
from diagramas import datos, placas, piezas  # noqa: E402
from diagramas.hoja import Hoja, C_VDD, C_GND, C_TX, C_RX, C_SIG, MUTE  # noqa: E402

SALIDA = os.path.join(AQUI, "reloj-tm1637-675.svg")
MONO = 'font-family="Consolas, Courier New, monospace"'

d = datos.cargar("pic12f675")
assert [datos.pin(d, n)["nombre"] for n in (1, 2, 3, 4, 5, 8)] == ["VDD", "GP5", "GP4", "GP3", "GP2", "VSS"]

h = Hoja(1500, 780, "Reloj PIC12F675 y TM1637", "Diagrama de montaje visto desde arriba; probado en hardware por el autor del proyecto")
h.txt(30, 40, "Reloj PIC12F675 + TM1637", 25, "#0f172a", peso="bold")
h.txt(30, 65, "Montaje pictórico · PIC programado con main.c (XC8) · oscilador interno de 4 MHz · alimentación regulada de 5 V", 14, MUTE)
h.rect(20, 85, 990, 665, "#fff", "#cbd5e1", 1, 8)
h.txt(50, 120, "+5 V regulados", 15, C_VDD, peso="bold")
h.cable([(50, 135), (975, 135)], C_VDD, 5)
h.cable([(50, 690), (975, 690)], C_GND, 5)
h.txt(50, 720, "GND / 0 V", 15, C_GND, peso="bold")

usados = {1: (C_VDD, "1 VDD"), 2: (C_TX, "2 GP5"), 3: (C_RX, "3 GP4"), 4: (C_SIG, "4 GP3"), 5: (C_SIG, "5 GP2"), 8: (C_GND, "8 VSS")}
g = placas.dibujar_dip(h, d, 640, 180, usados)
y, L, R = g["y"], g["izq"], g["der"]

# Alimentacion del PIC (los cruces sin punto son puentes)
h.cable([(L, y[1]), (500, y[1]), (500, 135)], C_VDD); h.nodo(500, 135, C_VDD)
h.cable([(R, y[8]), (825, y[8]), (825, 690)], C_GND); h.nodo(825, 690, C_GND)

# Modulo TM1637 dibujado en vectores: PCB azul, ventana con cuatro digitos y cabecera de 4 pines (CLK, DIO, VCC, GND)
h.rect(62, 375, 254, 132, "#1d4ed8", "#1e3a8a", 1.5, 8)
h.rect(97, 397, 182, 80, "#0f172a", "#020617", 1, 4)
for i in range(4):
    h.txt(110 + i * 42, 458, "8", 54, "#334155", fam=MONO, peso="bold")
h.txt(188, 440, ":", 40, "#334155", "middle", "bold", fam=MONO)
for cx, cy in ((74, 387), (304, 387), (74, 495), (304, 495)):
    h.add(f'<circle cx="{cx}" cy="{cy}" r="6" fill="#f1f5f9" stroke="#1e3a8a" stroke-width="1.5"/>')
h.txt(189, 497, "4-Digit Display", 11, "#e2e8f0", "middle", "bold")
h.rect(296, 413, 44, 56, "#0f172a", "#020617", 1, 3)
for k, (nombre, yy) in enumerate((("CLK", 420.52), ("DIO", 433.68), ("VCC", 446.84), ("GND", 460))):
    h.rect(300, yy - 3, 38, 6, "#9ca3af", "#6b7280", 0.5, 2)
    h.txt(293, yy + 3.5, nombre, 8, "#e2e8f0", "end", "bold")
h.txt(189, 530, "Módulo TM1637 (confirma el orden de pines)", 12, MUTE, "middle")

h.cable([(340, 446.84), (345, 446.84), (345, 135)], C_VDD); h.nodo(345, 135, C_VDD)
h.cable([(340, 460), (365, 460), (365, 690)], C_GND); h.nodo(365, 690, C_GND)
h.cable([(L, y[2]), (390, y[2]), (390, 420.52), (340, 420.52)], C_TX)
h.cable([(L, y[3]), (410, y[3]), (410, 433.68), (340, 433.68)], C_RX)

# GP3 (HORAS): 10 kOhm a +5 V, obligatoria (GP3 no tiene pull-up interno)
h.cable([(462, y[4]), (462, 135)], C_SIG); h.nodo(462, y[4], C_SIG); h.nodo(462, 135, C_VDD)
piezas.resistencia(h, 462, 175, "10k", True, etq=False)
h.txt(462, 112, "10 kΩ obligatoria en GP3", 12, C_GND, "middle", "bold")

# Pulsadores: HORAS (GP3) y MINUTOS (GP2) a GND
h.cable([(L, y[4]), (462, y[4]), (462, 475), (528, 475)], C_SIG)
h.cable([(572, 475), (600, 475), (600, 690)], C_GND); h.nodo(600, 690, C_GND)
piezas.pulsador(h, 550, 485, "HORAS")
h.cable([(R, y[5]), (840, y[5]), (840, 475), (843, 475)], C_SIG)
h.cable([(887, 475), (905, 475), (905, 690)], C_GND); h.nodo(905, 690, C_GND)
piezas.pulsador(h, 865, 485, "MINUTOS")

# Desacoplo entre alimentacion y tierra
h.cable([(930, 135), (930, 340)], C_VDD); h.cable([(930, 400), (930, 690)], C_GND)
piezas.condensador(h, 930, 370, "100 nF"); h.nodo(930, 135, C_VDD); h.nodo(930, 690, C_GND)
h.txt(50, 740, "Vista superior · muesca arriba · punto amarillo = pata 1 · cruces sin punto no se unen", 12, MUTE)

h.txt(1040, 115, "Conexiones", 19, "#0f172a", peso="bold")
filas = [("1 VDD", "+5 V"), ("8 VSS", "GND"), ("2 GP5", "CLK del TM1637 (directo, sin resistencia)"), ("3 GP4", "DIO del TM1637 (directo, sin resistencia)"),
         ("4 GP3", "Pulsador HORAS a GND + 10 kΩ a +5 V"), ("5 GP2", "Pulsador MINUTOS a GND (pull-up interno)"), ("6 GP1 / 7 GP0", "Sin conexión"),
         ("TM1637 VCC", "+5 V"), ("TM1637 GND", "GND")]
for i, (a, b) in enumerate(filas):
    yy = 150 + i * 29
    h.txt(1040, yy, a, 14, "#334155", peso="bold")
    h.txt(1190, yy, b, 13, "#334155")
h.txt(1040, 445, "Para armarlo", 18, "#0f172a", peso="bold")
for i, linea in enumerate(["1. Con la fuente apagada, une las tierras.", "2. Conecta +5 V y el condensador al PIC.", "3. Conecta CLK y DIO según la tabla.",
                           "4. Pon la 10 kΩ de GP3 (pata 4) a +5 V.", "5. Conecta los pulsadores y enciende."]):
    h.txt(1040, 478 + i * 25, linea, 13, "#334155")
for i, linea in enumerate(["Sin la 10 kΩ en GP3 las horas cambian solas.", "Comprueba el orden de pines del módulo real.",
                           "Grabar con el PIC en el programador, no en el circuito."]):
    h.txt(1040, 633 + i * 23, linea, 13, "#b91c1c")
h.txt(1040, 712, "Probado por el autor: el display y los dos botones", 13, "#15803d", peso="bold")
h.txt(1040, 733, "funcionan con la 10 kΩ en GP3 (sin medir tiempos).", 13, "#15803d")

h.volcar_rotulos()
with open(SALIDA, "w", encoding="utf-8") as f:
    f.write(h.svg())
ET.parse(SALIDA)
print(SALIDA)
