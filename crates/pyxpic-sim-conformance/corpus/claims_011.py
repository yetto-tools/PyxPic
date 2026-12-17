from pyxpic.periph.gpio import RA4
from pyxpic.periph.timer import TMR0, T0CKI
def main() -> None:
    TMR0.start(prescaler=1, source=T0CKI)
    RA4.input()
