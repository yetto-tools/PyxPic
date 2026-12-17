from pyxpic.device import PIC16F887
T: Rom[u8] = [1]
v: u8 = 0
k: u8 = 0
def main() -> None:
    global v
    v = T[k]
