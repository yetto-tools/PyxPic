from pyxpic.device import PIC16F887
a: u8 = 0
b: u8 = 0
c: i8 = 0
d: i8 = 0
e: u16 = 0
f: i16 = 0
x8: u8 = 200
y8: u8 = 2
xs: i8 = -7
ys: i8 = 2
x16: u16 = 1000
y16: u16 = 7
z: i16 = -1000
w: i16 = 7
def main() -> None:
    global a, b, c, d, e, f
    a = x8 * y8
    b = x8 // y8 + x8 % y8
    c = xs // ys
    d = xs % ys
    e = x16 * y16
    f = z // w
