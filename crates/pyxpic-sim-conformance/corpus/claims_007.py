from pyxpic.regs import OPTION_REG
from pyxpic.periph.gpio import RA4
def main() -> None:
    OPTION_REG.T0CS.set()
    RA4.input()
