from pyxpic.device import PIC16F887
CLOCK: Internal
FREQUENCY: 4MHz
voltage: Fixed[uint8, 2] = 1.10
current: Fixed[uint8, 2] = 0.50
power: Fixed[uint8, 2] = 0
a: Fixed[uint8, 2] = 1.50
b: Fixed[uint8, 2] = 1.25
m: Fixed[uint8, 2] = 0


def main() -> None:
    global power, m
    power = voltage * current
    m = a * b
