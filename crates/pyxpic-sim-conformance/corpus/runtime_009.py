from pyxpic.device import PIC16F887
r: u8 = 0
s: u16 = 0
a: u8 = 3
b: u16 = 5
def main() -> None:
    global r, s
    r = a * a
    r = a * r
    s = b * b
    r = a // 3
