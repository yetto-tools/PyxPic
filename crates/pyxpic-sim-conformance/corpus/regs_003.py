from pyxpic.device import PIC16F887
from pyxpic.regs import TRISB, TRISC, PR2, ANSEL, EEDAT, STATUS, INTCON, OPTION_REG
n: u8 = 0
def main() -> None:
    global n
    EEDAT.write(0)
    i: u8 = 0
    while i < 5:
        EEDAT.write(EEDAT.read() + i)
        i += 1
    if EEDAT.EEDAT0.value() == 0:
        n = 1
    n += EEDAT.read()
