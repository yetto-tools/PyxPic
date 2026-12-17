from pyxpic.device import PIC16F887


def caller() -> None:
    callee()


def main() -> None:
    RD0.output()
    RD0.on()
    caller()
    RD0.off()
    pad_a()
    pad_b()
