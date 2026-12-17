from pyxpic.device import PIC16F887
CLOCK: Internal
FREQUENCY: 4MHz
t: Fixed[int16, 2] = 25.37
u: Fixed[int16, 2] = 0
k: Fixed[int16, 2] = 0.25


def main() -> None:
    global t, u
    t = t + 1.25
    u = t - k
    t += 1.25
