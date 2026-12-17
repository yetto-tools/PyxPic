from pyxpic.bits import swap, rol_c, ror_c, clear_carry, set_carry, carry, bit_set, bit_clear, bit_test
a: u8 = 1
n: u8 = 1
def main() -> None:
    global a
    bit_set(a, n)
