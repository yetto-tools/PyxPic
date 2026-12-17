from pyxpic.device import PIC16F887
CLOCK: Internal
FREQUENCY: 4MHz
a: Fixed[uint8, 2] = 1.10
b: Fixed[uint8, 2] = 0.50


def main() -> None:
    x: Fixed[uint8, 2] = a * b
