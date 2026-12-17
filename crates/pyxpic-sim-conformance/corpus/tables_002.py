from pyxpic.device import PIC16F887
T: Rom[u8] = [1, 2, 3]
a: u8 = 0
b: u8 = 0
c: u8 = 0
idx: u8 = 200
def main() -> None:
    global a, b, c, idx
    a = T[idx]
    idx = 3
    b = T[idx]
    idx = 2
    c = T[idx]
