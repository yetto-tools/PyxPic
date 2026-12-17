from pyxpic.device import PIC16F887
T: Rom[u8] = [1, 2, 3, 4]
n: u8 = 0
def main() -> None:
    global n
    n = len(T)
    k: u8 = len(T) + 1
    n += k
