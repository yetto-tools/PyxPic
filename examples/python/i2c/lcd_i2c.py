"""Pantalla LCD 16x2 (HD44780) con la mochila I2C PCF8574: escribe "Hola PyxPic" en la primera linea y "I2C 100 kHz" en la segunda.

Conexion: RC3/SCL y RC4/SDA del PIC a SCL y SDA de la mochila, con resistencias de pull-up de 4,7 kohm a VDD en cada linea (el PIC no las tiene: muchas mochilas
ya traen las suyas); VDD y tierra comunes. La direccion de la mochila es 0x27 (PCF8574) o 0x3F (PCF8574A): se escribe ya desplazada (0x4E o 0x7E), que es lo que el
bus transmite con el bit R/W en 0. Cableado de la mochila mas comun: P0 = RS, P1 = RW, P2 = E, P3 = luz de fondo, P4 a P7 = D4 a D7; si la tuya es otra, cambia
las cuatro constantes de abajo.

El I2C usa el MSSP del PIC16F887 en modo maestro por medio de pyxpic.periph.i2c (docs/sdk-i2c.md). Cada byte hacia la mochila
es una transaccion completa (START, direccion, dato, STOP); el pulso de E se manda como dos bytes. Los tiempos son los del HD44780: E activo mas de 450 ns
(aqui, una transaccion de bus entera), 37 us por orden (se espera 100 us) y 1,52 ms tras borrar la pantalla (se espera 2 ms).
Entrada: ninguna.
"""
from pyxpic.device import PIC16F887
from pyxpic.periph.i2c import I2C
from pyxpic.system.time import delay_us, pause

CLOCK: Internal
FREQUENCY: 4MHz

DIRECCION: uint8 = 0x4E        # 0x27 << 1 (PCF8574 con A0, A1 y A2 abiertos); PCF8574A: 0x7E
BIT_RS:    uint8 = 0x01
BIT_E:     uint8 = 0x04
BIT_LUZ:   uint8 = 0x08

LINEA1: Rom[uint8] = [72, 111, 108, 97, 32, 80, 121, 120, 80, 105, 99]              # "Hola PyxPic"
LINEA2: Rom[uint8] = [73, 50, 67, 32, 49, 48, 48, 32, 107, 72, 122]           # "I2C 100 kHz"


def expansor(dato: uint8) -> None:
    I2C.begin()                           # START
    I2C.write(DIRECCION)                  # direccion + escritura
    I2C.write(dato)
    I2C.end()                             # STOP


def nibble(n: uint8, rs: uint8) -> None:
    # los 4 bits en P7..P4, la luz y RS abajo; E sube y baja para que el HD44780 los tome
    v: uint8 = (n << 4) | BIT_LUZ | rs
    expansor(v | BIT_E)
    expansor(v)


def enviar(b: uint8, rs: uint8) -> None:
    nibble(b >> 4, rs)
    nibble(b & 0x0F, rs)
    delay_us(100)                         # una orden tarda 37 us


def pantalla_iniciar() -> None:
    pause(200)                            # el HD44780 pide mas de 40 ms tras alimentarse; algunos modelos (Proteus JHD-2X16-I2C) tardan mas
    nibble(3, 0)                          # secuencia de arranque a 4 bits (datasheet del HD44780)
    pause(5)
    nibble(3, 0)
    delay_us(150)
    nibble(3, 0)
    nibble(2, 0)                          # pasa a 4 bits
    enviar(0x28, 0)                       # 4 bits, 2 lineas, 5x8
    enviar(0x0C, 0)                       # pantalla encendida, sin cursor
    enviar(0x01, 0)                       # borrar
    pause(2)                              # el borrado tarda 1,52 ms
    enviar(0x06, 0)                       # el cursor avanza a la derecha


def main() -> None:
    I2C.start(freq=100000)
    pantalla_iniciar()
    enviar(0x80, 0)                       # primera linea
    for i in range(11):
        enviar(LINEA1[i], BIT_RS)
    enviar(0xC0, 0)                       # segunda linea
    for i in range(11):
        enviar(LINEA2[i], BIT_RS)
    while True:
        pass
