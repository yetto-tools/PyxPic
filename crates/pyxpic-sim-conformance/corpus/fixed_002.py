from pyxpic.device import PIC16F887
CLOCK: Internal
FREQUENCY: 4MHz
a: Fixed[int8, 2] = -0.50
b: Fixed[int8, 2] = 1.20
sq: Fixed[int8, 2] = 0
m: Fixed[int8, 2] = 0


def main() -> None:
    global sq, m
    sq = a * a
    m = a * b
