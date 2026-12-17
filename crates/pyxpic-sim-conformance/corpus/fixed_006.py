from pyxpic.device import PIC16F887
CLOCK: Internal
FREQUENCY: 4MHz
t: Fixed[int16, 2] = 25.37
big: uint8 = 0
small: uint8 = 0
eq: uint8 = 0
neg: Fixed[int16, 2] = 0


def main() -> None:
    global big, small, eq, neg
    if t > 25.0:
        big = 1
    if t < 2.5:
        small = 1
    if t == 25.37:
        eq = 1
    neg = -t
