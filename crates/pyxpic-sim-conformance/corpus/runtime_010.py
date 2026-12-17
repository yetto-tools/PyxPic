from pyxpic.device import PIC16F887
a: u8 = 3
b: u16 = 5
c: i8 = -3
d: i16 = -5
r: u16 = 0
def main() -> None:
    global r
    r = u16(a * a) + b * b + u16(c // c) + u16(d // d) + u16(a // a) + u16(b // b)
