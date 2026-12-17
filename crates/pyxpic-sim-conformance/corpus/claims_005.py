from pyxpic.regs import RCSTA
from pyxpic.periph.gpio import RD0
def main() -> None:
    RCSTA.SPEN.set()
    RD0.output()
    RD0.on()
