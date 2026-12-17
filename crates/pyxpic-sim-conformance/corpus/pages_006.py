from pyxpic.device import PIC16F887
r: u8 = 0
def f() -> None:
    global r
    r += 1


def main() -> None:
    f()
    f()
