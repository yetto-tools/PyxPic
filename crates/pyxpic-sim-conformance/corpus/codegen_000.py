from pyxpic.device import PIC16F887
CLOCK_HZ: Const[uint32] = 4_000_000
a: uint32 = 0x12345678
r: uint32 = 0
def main() -> None:
    global r
    r = a << 24
