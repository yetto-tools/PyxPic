from pyxpic.device import PIC16F887
from pyxpic.regs import TRISB, TRISC, PR2, ANSEL, EEDAT, STATUS, INTCON, OPTION_REG
a: u8 = 0
b: u8 = 0
c: u8 = 0
def main() -> None:
    global a, b, c
    ANSEL.write(0)
    ANSEL.ANS5.set()
    ANSEL.ANS0.toggle()
    OPTION_REG.write(0xFF)
    OPTION_REG.T0CS.clear()
    a = ANSEL.read()
    b = OPTION_REG.read()
    c = INTCON.GIE.value()
