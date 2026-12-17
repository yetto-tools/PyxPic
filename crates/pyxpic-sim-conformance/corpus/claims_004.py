from pyxpic.regs import SSPCON
from pyxpic.periph.gpio import RA5
def main() -> None:
    SSPCON.SSPEN.set()
    RA5.output()
