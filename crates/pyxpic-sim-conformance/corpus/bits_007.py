from pyxpic.bits import swap, rol_c, ror_c, clear_carry, set_carry, carry, bit_set, bit_clear, bit_test
a: u8 = 0
def main() -> None:
    global a
    a = swap(a)
    bit_set(a, 6)
    bit_clear(a, 1)
