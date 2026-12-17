from pyxpic.device import PIC16F887
from pyxpic.regs import TRISB, TRISC, PR2, ANSEL, EEDAT, STATUS, INTCON, OPTION_REG
a: u8 = 0
b: u8 = 0
c: u8 = 0
d: u8 = 0
def main() -> None:
    global a, b, c, d
    TRISB.write(0xA5)
    PR2.write(0x3C)
    EEDAT.write(0x77)
    ANSEL.write(0x81)
    a = TRISB.read()
    b = PR2.read()
    c = EEDAT.read()
    d = ANSEL.read()
