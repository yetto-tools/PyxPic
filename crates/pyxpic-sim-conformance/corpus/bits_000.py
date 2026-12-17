from pyxpic.bits import swap, rol_c, ror_c, clear_carry, set_carry, carry, bit_set, bit_clear, bit_test
a: u8 = 0xA5
b: u8 = 0
c: u8 = 0
def main() -> None:
    global a, b, c
    b = swap(a)
    a = swap(a)
    c = swap(0x1F)
