"""Copia RA0/AN0 en RB0 para probar la entrada digital en MPLAB X Simulator."""
from pyxpic.device import PIC16F873A
from pyxpic.periph.gpio import RA0, RB0

CLOCK: Crystal
FREQUENCY: 4MHz


def main() -> None:
    RA0.input()
    RB0.output()
    while True:
        if RA0.value() == 1:
            RB0.on()
        else:
            RB0.off()
