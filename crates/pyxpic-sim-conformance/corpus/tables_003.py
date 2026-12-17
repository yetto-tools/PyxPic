from pyxpic.device import PIC16F887
T: Rom[u8] = [7, 8, 9]
v: u8 = 0
def main() -> None:
    global v
    v = T[1]
