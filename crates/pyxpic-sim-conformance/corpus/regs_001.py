from pyxpic.device import PIC16F887
from pyxpic.regs import TRISB, TRISC, PR2, ANSEL, EEDAT, STATUS, INTCON, OPTION_REG
x: u8 = 0
y: u8 = 0
z: u8 = 0
def main() -> None:
    global x, y, z
    TRISC.write(0x0F)
    TRISC.TRISC7.set()
    TRISC.TRISC0.clear()
    TRISC.TRISC3.toggle()
    TRISC.TRISC4.toggle()
    x = TRISC.read()
    y = TRISC.TRISC7.value()
    z = TRISC.TRISC0.value()
