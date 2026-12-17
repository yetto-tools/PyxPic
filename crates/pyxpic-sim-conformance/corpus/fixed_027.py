from pyxpic.device import PIC16F887
CLOCK: Internal
FREQUENCY: 4MHz
q: QFixed[int16, 8] = 1.5
n: QFixed[int16, 8] = -1.5
r: QFixed[int16, 8] = 0
m: QFixed[int16, 8] = 0


def main() -> None:
    global r, m
    r = q * q
    m = n * q
