#pragma device 18F2550
# Blink en RB0 (pin 21) y RA5 (pin 7), cristal de 20 MHz.
# PyxPic todavia NO compila PIC18: este proyecto queda listo para cuando exista el backend.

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

from pyxpic.periph.gpio import RA5, RB0
from pyxpic.system.time import pause

CLOCK: Crystal
FREQUENCY: 20MHz


def main() -> None:
    RB0.output()
    RA5.output()
    while True:
        RB0.toggle()
        RA5.toggle()
        pause(500)
