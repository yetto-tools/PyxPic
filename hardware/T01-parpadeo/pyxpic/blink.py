"""T01 - Version PyxPic: LED en RD0, 500 ms encendido y 500 ms apagado, INTOSC a 4 MHz (PIC16F887).

Mismo comportamiento que ../referencia/blink.c (MPLAB XC8). Se compila con MCLRE=ON, como la referencia:
    pyxpic build blink.py --config MCLRE=ON -o build/blink.hex
"""
from pyxpic.device import PIC16F887
from pyxpic.periph.gpio import RD0
from pyxpic.system.time import pause

CLOCK: Internal
FREQUENCY: 4MHz


@init_device
def configurar() -> None:
    RD0.output()


def main() -> None:
    while True:
        RD0.on()
        pause(500)
        RD0.off()
        pause(500)
