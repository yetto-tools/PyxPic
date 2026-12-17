from pyxpic.regs import SSPCON
from pyxpic.periph.gpio import RC3
def main() -> None:
    SSPCON.SSPEN.set()
    RC3.output()
