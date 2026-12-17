from pyxpic.bits import swap, rol_c, ror_c, clear_carry, set_carry, carry, bit_set, bit_clear, bit_test
c: bool = False
def main() -> None:
    global c
    c = carry()
