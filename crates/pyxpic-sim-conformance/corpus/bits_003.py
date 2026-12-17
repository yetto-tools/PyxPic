from pyxpic.bits import swap, rol_c, ror_c, clear_carry, set_carry, carry, bit_set, bit_clear, bit_test
src: u8 = 0x81
dst: u8 = 0
out: bool = False
def main() -> None:
    global src, dst, out
    clear_carry()
    dst = rol_c(src)
    out = carry()
