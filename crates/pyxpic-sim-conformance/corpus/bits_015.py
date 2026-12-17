from pyxpic.bits import swap, rol_c, ror_c, clear_carry, set_carry, carry, bit_set, bit_clear, bit_test
a: u8 = 1
b: u8 = 0
def main() -> None:
    global b
    clear_carry()
    b = rol_c(a) + 1
