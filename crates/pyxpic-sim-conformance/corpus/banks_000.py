from pyxpic.device import PIC16F887
CLOCK_HZ: Const[uint32] = 4_000_000

TABLA: Rom[uint8] = [3, 1, 4, 1, 5, 9, 2, 6]
buf: uint8[12]
ini: uint8[6] = [9, 0, 8, 0, 7, 6]
a8: uint8 = 200
b8: uint8 = 77
s8: int8 = -5
a16: uint16 = 51234
s16: int16 = -1234
a32: uint32 = 123456789
r8: uint8 = 0
r16: uint16 = 0
q16: uint16 = 0
r32: uint32 = 0
menor: uint8 = 0
mayor: uint8 = 0
iguales: uint8 = 0
n: uint8 = 3


def mezcla(x: uint16, y: uint8) -> uint16:
    z: uint16 = x + uint16(y)
    return z ^ 0x5A5A


def main() -> None:
    global r8, r16, q16, r32, menor, mayor, iguales
    for i in range(12):
        buf[i] = TABLA[i] + a8
    for i in range(6):
        buf[i] += ini[i]
    r8 = a8 + b8 - uint8(s8)
    r8 ^= buf[n] | (a8 & b8)
    r8 = r8 << n
    r16 = mezcla(a16, b8) + a16 * uint16(n)
    q16 = r16 // uint16(b8) + r16 % uint16(a8)
    r16 = r16 >> n
    r32 = a32 * uint32(b8) + uint32(a16)
    r32 -= uint32(q16)
    for i in range(12):
        if int8(buf[i]) < s8:
            menor += 1
        if s16 + int16(buf[i]) > -1200:
            mayor += 1
        if buf[i] == ini[0] or a16 == r16:
            iguales += 1
        if a32 >= r32 and not buf[i] != buf[0]:
            iguales += 10
