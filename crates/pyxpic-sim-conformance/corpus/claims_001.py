from pyxpic.regs import RCSTA
from pyxpic.periph.gpio import RC7
def main() -> None:
    RCSTA.write(0x90)
    RC7.input()
