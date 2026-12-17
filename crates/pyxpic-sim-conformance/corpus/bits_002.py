from pyxpic.bits import swap, rol_c, ror_c, clear_carry, set_carry, carry, bit_set, bit_clear, bit_test
a: u8 = 0x01
b: u8 = 0x00
out: bool = False
def main() -> None:
    global a, b, out
    set_carry()
    a = ror_c(a)
    b = ror_c(b)
    out = carry()
