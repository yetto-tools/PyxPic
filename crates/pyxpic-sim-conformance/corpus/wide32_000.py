from pyxpic.device import PIC16F887
CLOCK: Internal
FREQUENCY: 4MHz
big: uint32 = 3_000_000_000
small: uint8 = 7
K: Const[uint32] = 70_000


def main() -> None:
    global big
    big = big + K
