from pyxpic.device import PIC16F887
CLOCK: Internal
FREQUENCY: 4MHz
a: Fixed[int16, 2] = 1.0
n: uint8 = 3


def main() -> None:
    x: Fixed[int16, 2] = a * n
