from pyxpic.device import PIC16F887
T: Rom[u8] = [10, 20, 30, 40, 50]
sum: u16 = 0
x: u8 = 0
def main() -> None:
    global sum, x
    for i in range(5):
        sum += u16(T[i])
        x = x ^ T[i]
