from pyxpic.device import PIC16F887


def high(x: u8) -> u8:
    return x + low()


def main() -> None:
    global out
    pad0()
    pad1()
    pad2()
    pad3()
    out = high(10) + low()
