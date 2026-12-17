from pyxpic.bits import swap, rol_c, ror_c, clear_carry, set_carry, carry, bit_set, bit_clear, bit_test
lo: u8 = 0x03
hi: u8 = 0x00
def main() -> None:
    global lo, hi
    for i in range(12):
        clear_carry()
        lo = rol_c(lo)
        hi = rol_c(hi)
