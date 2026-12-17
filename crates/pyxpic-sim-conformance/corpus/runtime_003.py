from pyxpic.device import PIC16F887
r: u8 = 0
a: u8 = 3
b: u8 = 5
def main() -> None:
    global r
    r = a * b
