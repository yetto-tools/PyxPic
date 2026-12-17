from pyxpic.regs import CM1CON0, OPTION_REG
def main() -> None:
    OPTION_REG.T0CS.set()
    CM1CON0.C1OE.set()
