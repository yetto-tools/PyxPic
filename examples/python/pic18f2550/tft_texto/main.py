# Texto en una TFT ST7789 de 240x240 (GMT130-V1.0, sin CS) con PIC18F2550 y cristal de 20 MHz.
# Equivale al ejemplo de Arduino: fondo negro y "UNIT ELECTRONICS" en blanco sobre azul, tamaño 2.
# RB0 = SCK (SCL), RB1 = SDA, RB2 = DC, RB3 = RES.

#pragma config PLLDIV = 5
#pragma config CPUDIV = OSC1_PLL2
#pragma config FCMEN = OFF
#pragma config IESO = OFF
#pragma config PWRT = ON
#pragma config BOR = ON
#pragma config WDT = OFF
#pragma config MCLRE = ON
#pragma config PBADEN = OFF
#pragma config LVP = OFF
#pragma config XINST = OFF

from pyxpic.device import PIC18F2550
from pyxpic.periph.gpio import RB0, RB1, RB2, RB3
from pyxpic.system.time import pause

CLOCK: Crystal
FREQUENCY: 20MHz

# cinco columnas por letra: ' ', 'U', 'N', 'I', 'T', 'E', 'L', 'C', 'R', 'O', 'S'
FUENTE: Rom[uint8] = [
    0x00, 0x00, 0x00, 0x00, 0x00,
    0x3F, 0x40, 0x40, 0x40, 0x3F,
    0x7F, 0x04, 0x08, 0x10, 0x7F,
    0x00, 0x41, 0x7F, 0x41, 0x00,
    0x01, 0x01, 0x7F, 0x01, 0x01,
    0x7F, 0x49, 0x49, 0x49, 0x41,
    0x7F, 0x40, 0x40, 0x40, 0x40,
    0x3E, 0x41, 0x41, 0x41, 0x22,
    0x7F, 0x09, 0x19, 0x29, 0x46,
    0x3E, 0x41, 0x41, 0x41, 0x3E,
    0x46, 0x49, 0x49, 0x49, 0x31
]
# cada letra del texto, por su posicion en FUENTE
TEXTO: Rom[uint8] = [1, 2, 3, 4, 0, 5, 6, 5, 7, 4, 8, 9, 2, 3, 7, 10]


def enviar(dato: uint8) -> None:
    # SPI modo 3: SCK en reposo alto, la pantalla lee en el flanco de subida
    for i in range(8):
        RB0.off()
        if (dato & 0x80) != 0:
            RB1.on()
        else:
            RB1.off()
        RB0.on()
        dato = dato << 1


def comando(c: uint8) -> None:
    RB2.off()
    enviar(c)


def datos(d: uint8) -> None:
    RB2.on()
    enviar(d)


def ventana(x0: uint8, x1: uint8, y0: uint8, y1: uint8) -> None:
    comando(0x2A)
    datos(0)
    datos(x0)
    datos(0)
    datos(x1)
    comando(0x2B)
    datos(0)
    datos(y0)
    datos(0)
    datos(y1)
    comando(0x2C)
    RB2.on()


def iniciar() -> None:
    RB0.on()
    RB3.on()
    pause(50)
    RB3.off()
    pause(20)
    RB3.on()
    pause(150)
    comando(0x01)    # SWRESET
    pause(150)
    comando(0x11)    # SLPOUT
    pause(150)
    comando(0x3A)    # COLMOD: RGB565
    datos(0x55)
    comando(0x36)    # MADCTL
    datos(0x00)
    comando(0x21)    # inversion (paneles IPS)
    comando(0x13)    # modo normal
    pause(10)
    comando(0x29)    # pantalla encendida
    pause(100)


def ocho_pulsos() -> None:
    # sin bucle: pintar la pantalla entera tarda mucho menos
    RB0.off()
    RB0.on()
    RB0.off()
    RB0.on()
    RB0.off()
    RB0.on()
    RB0.off()
    RB0.on()
    RB0.off()
    RB0.on()
    RB0.off()
    RB0.on()
    RB0.off()
    RB0.on()
    RB0.off()
    RB0.on()


def negro() -> None:
    ventana(0, 239, 0, 239)
    RB1.off()
    for y in range(240):
        for x in range(240):
            # un pixel negro son 16 bits a cero: basta con dar los pulsos
            ocho_pulsos()
            ocho_pulsos()


def letra(posicion: uint8) -> None:
    base: uint8 = TEXTO[posicion] * 5
    x: uint8 = posicion * 12          # 6 columnas x tamaño 2
    ventana(x, x + 11, 0, 15)
    for fila in range(16):
        for col in range(12):
            columna: uint8 = col >> 1
            punto: uint8 = 0
            if columna < 5:
                punto = (FUENTE[base + columna] >> (fila >> 1)) & 1
            if punto != 0:
                datos(0xFF)           # blanco
                datos(0xFF)
            else:
                datos(0x00)           # azul
                datos(0x1F)


def main() -> None:
    RB0.output()
    RB1.output()
    RB2.output()
    RB3.output()
    iniciar()
    negro()
    for p in range(16):
        letra(p)
