from pyxpic.device import PIC16F887
from pyxpic.regs import TRISB, TRISC, PR2, ANSEL, EEDAT, STATUS, INTCON, OPTION_REG
z: u8 = 0
def main() -> None:
    global z
    STATUS.C.set()
    STATUS.DC.clear()
    z = STATUS.C.value()
