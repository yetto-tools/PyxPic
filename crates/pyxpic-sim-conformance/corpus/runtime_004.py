from pyxpic.device import PIC16F887
r: i16 = 0
a: i16 = -300
b: i16 = 7
def main() -> None:
    global r
    r = a // b
