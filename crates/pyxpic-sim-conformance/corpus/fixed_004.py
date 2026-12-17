from pyxpic.device import PIC16F887
CLOCK: Internal
FREQUENCY: 4MHz
t: Fixed[int16, 2] = 25.37
a: Fixed[int16, 2] = 0
b: Fixed[int16, 2] = 0
d: Fixed[int16, 2] = 0
u: Fixed[uint16, 2] = 100.00
h: Fixed[uint16, 2] = 0
z: Fixed[uint8, 2] = 2.00
w: Fixed[uint8, 2] = 0


def main() -> None:
    global a, b, d, h, w
    a = t * 2
    b = t * 0.5
    d = t / 2
    h = u / 4
    w = z * 1.25
