from pyxpic.device import PIC16F887
CLOCK_HZ: Const[uint32] = 4_000_000
grande: uint8[120]

def main() -> None:
    grande[0] = 1
