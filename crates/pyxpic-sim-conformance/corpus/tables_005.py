from pyxpic.device import PIC16F887
A: Rom[u8] = [1, 2, 3]
B: Rom[u8] = [100, 101, 102, 103]
r: u16 = 0
def f(i: u8, j: u8) -> u8:
    return A[i] + B[j]


def main() -> None:
    global r
    r = u16(f(2, 3))
    r += u16(f(9, 9))
