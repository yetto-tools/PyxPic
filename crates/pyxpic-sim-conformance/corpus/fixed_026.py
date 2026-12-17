from pyxpic.device import PIC16F887
CLOCK: Internal
FREQUENCY: 4MHz
a: Fixed[int16, 2] = -2.5
b: Fixed[int16, 2] = 1.5
m: Fixed[int16, 2] = 0
t: Fixed[int16, 2] = 25.37
x: Fixed[int16, 2] = 0
fine: Fixed[int16, 3] = 0
back: Fixed[int16, 2] = 0


def main() -> None:
    global m, x, fine, back
    m = a * b
    x = t * 1.5
    fine = Fixed[int16, 3](t)
    back = Fixed[int16, 2](fine)
