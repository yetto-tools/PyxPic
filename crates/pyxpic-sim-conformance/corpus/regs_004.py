from pyxpic.device import PIC16F887
from pyxpic.regs import TRISB, TRISC, PR2, ANSEL, EEDAT, STATUS, INTCON, OPTION_REG
v: u8 = 0
def main() -> None:
    global v
    ANSEL.write(0x12)
    v = 7
    v += ANSEL.read()
