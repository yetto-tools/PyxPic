from pyxpic.regs import CM2CON0
from pyxpic.periph.gpio import RA5
def main() -> None:
    CM2CON0.C2OE.set()
    RA5.output()
