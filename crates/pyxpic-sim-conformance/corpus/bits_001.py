from pyxpic.bits import swap, rol_c, ror_c, clear_carry, set_carry, carry, bit_set, bit_clear, bit_test
lo: u8 = 0x81
hi: u8 = 0x40
out: bool = False
def main() -> None:
    global lo, hi, out
    clear_carry()
    lo = rol_c(lo)
    hi = rol_c(hi)
    out = carry()
