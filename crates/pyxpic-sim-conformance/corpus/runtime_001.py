from pyxpic.device import PIC16F887
z8: u8 = 0
z16: u16 = 0
zs: i8 = 0
q8: u8 = 0
r8: u8 = 0
q16: u16 = 0
r16: u16 = 0
qs: i8 = 0
rs: i8 = 0
n8: u8 = 77
n16: u16 = 5000
ns: i8 = -9
def main() -> None:
    global q8, r8, q16, r16, qs, rs
    q8 = n8 // z8
    r8 = n8 % z8
    q16 = n16 // z16
    r16 = n16 % z16
    qs = ns // zs
    rs = ns % zs
