from pyxpic.device import PIC16F887
CLOCK: Internal
FREQUENCY: 4MHz
a: Fixed[uint16, 3] = 3.300
b: Fixed[uint16, 3] = 0.250


def main() -> None:
    x: Fixed[uint16, 3] = a * b
