from pyxpic.regs import RCSTA
from pyxpic.periph.gpio import RC6
def main() -> None:
    RCSTA.SPEN.set()
    RC6.output()
    RC6.on()
