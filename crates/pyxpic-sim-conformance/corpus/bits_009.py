from pyxpic.bits import swap, rol_c, ror_c, clear_carry, set_carry, carry, bit_set, bit_clear, bit_test
a: u8 = 1
z: u8 = 0
def main() -> None:
    global a, z
    clear_carry()
    z = 1
    a = rol_c(a)
