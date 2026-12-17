from pyxpic.device import PIC16F887


@interrupt
def isr() -> None:
    global ticks
    ticks += 1


def main() -> None:
