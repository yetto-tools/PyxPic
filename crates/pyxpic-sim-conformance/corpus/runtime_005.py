from pyxpic.device import PIC16F887
a: u8 = 0
b: i8 = 0
c: u16 = 0
n8: u8 = 8
n200: u8 = 200
x: u8 = 0xFF
y: i8 = -2
z: u16 = 0xFFFF
def main() -> None:
    global a, b, c
    a = x << n8
    b = y >> n200
    c = z >> n200
