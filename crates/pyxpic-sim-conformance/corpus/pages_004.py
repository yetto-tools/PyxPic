from pyxpic.device import PIC16F887


def work() -> None:
    global look, prod, q
    look += u16(T[k])
    prod = m * n
    q = m // n


def main() -> None:
    global look
    work()
    pad0()
    pad1()
    work()
    pad2()
    work()
