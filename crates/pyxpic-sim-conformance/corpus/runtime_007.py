from pyxpic.device import PIC16F887
from pyxpic import interrupt
r_main: u16 = 0
r_isr: u16 = 0
am: u16 = 1234
bm: u16 = 567
ai: u16 = 4321
bi: u16 = 89


@interrupt
def isr() -> None:
    global r_isr
    r_isr = ai * bi


def main() -> None:
    global r_main
    r_main = am * bm
