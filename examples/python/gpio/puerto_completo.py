"""Puertos completos: los interruptores de PORTB se copian a PORTD, y el bit 7 se fuerza a 1.

PORTB.input() y PORTD.output() configuran los ocho pines (y los pasan a digital) con unas pocas
instrucciones; PORTD.read() y PORTD.write(x) son una instruccion de acceso al registro.
El segundo argumento de write es una mascara: solo se tocan los bits que valen 1 en ella.
"""

from pyxpic.device import PIC16F887
from pyxpic.periph.gpio import PORTB, PORTD

CLOCK: Internal
FREQUENCY: 4MHz


def main() -> None:
    PORTB.input()
    PORTD.output()
    while True:
        PORTD.write(PORTB.read())
        PORTD.write(0x80, 0x80)  # solo el bit 7: PORTD = (PORTD & 0x7F) | 0x80
