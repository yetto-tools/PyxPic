from pyxpic.device import PIC16F887
CLOCK: Internal
FREQUENCY: 4MHz
out: Fixed[uint8, 2] = 0


def power(v: Fixed[uint8, 2], i: Fixed[uint8, 2]) -> Fixed[uint8, 2]:
    return v * i


def main() -> None:
    global out
    out = power(1.10, 0.50)
