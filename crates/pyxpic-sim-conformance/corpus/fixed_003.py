from pyxpic.device import PIC16F887
CLOCK: Internal
FREQUENCY: 4MHz
q: QFixed[int8, 4] = 1.5
r: QFixed[int8, 4] = 0
n: QFixed[int8, 4] = -1.5
m: QFixed[int8, 4] = 0


def main() -> None:
    global r, m
    r = q * q
    m = n * q
