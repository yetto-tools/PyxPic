from pyxpic.device import PIC16F887
r: u8 = 0
n: u16 = 0x0100
x: u8 = 0x80
def main() -> None:
    global r
    r = x >> n
