from pyxpic.regs import CM1CON0
from pyxpic.periph.timer import TMR0, T0CKI
def main() -> None:
    TMR0.start(prescaler=1, source=T0CKI)
    CM1CON0.C1OE.set()
