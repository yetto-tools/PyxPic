from pyxpic.bits import swap, rol_c, ror_c, clear_carry, set_carry, carry, bit_set, bit_clear, bit_test
a: u8 = 1
c: bool = False
def main() -> None:
    global a, c
    clear_carry()
    a = a + 1
    c = carry()
