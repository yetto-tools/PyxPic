from pyxpic.device import PIC16F887
CLOCK: Internal
FREQUENCY: 4MHz
a: Fixed[int32, 3] = 1.0
b: Fixed[int32, 3] = 2.0


def main() -> None:
    x: Fixed[int32, 3] = a * b
