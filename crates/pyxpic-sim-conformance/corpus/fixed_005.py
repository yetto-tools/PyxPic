from pyxpic.device import PIC16F887
CLOCK: Internal
FREQUENCY: 4MHz
n: uint8 = 7
f: Fixed[int16, 2] = 0
back: uint8 = 0
t: Fixed[int16, 2] = 25.37
coarse: Fixed[int16, 1] = 0
q: QFixed[int8, 4] = 1.5
from_q: Fixed[int16, 2] = 0
neg: Fixed[int16, 2] = -2.5
neg_int: int8 = 0


def main() -> None:
    global f, back, coarse, from_q, neg_int
    f = Fixed[int16, 2](n)
    back = uint8(t)
    coarse = Fixed[int16, 1](t)
    from_q = Fixed[int16, 2](q)
    neg_int = int8(neg)
