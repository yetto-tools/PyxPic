from pyxpic.device import PIC16F887
x: u8 = 77
y: u16 = 5001
m8: u8 = 0
d8: u8 = 0
r8: u8 = 0
m16: u16 = 0
d16: u16 = 0
r16: u16 = 0
z: u8 = 0
def main() -> None:
    global m8, d8, r8, m16, d16, r16, z
    m8 = x * 4
    m8 = 8 * m8
    d8 = x // 8
    r8 = x % 16
    m16 = y * 2
    d16 = y // 64
    r16 = y % 256
    z = x * 0
