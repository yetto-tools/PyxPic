from pyxpic.device import PIC16F887
CLOCK: Internal
FREQUENCY: 4MHz
voltage: Fixed[uint16, 3] = 3.300
current: Fixed[uint16, 3] = 0.250
power: Fixed[uint16, 3] = 0


def main() -> None:
    global power
    power = voltage * current
