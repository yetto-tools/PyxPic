from pyxpic.bits import swap, rol_c, ror_c, clear_carry, set_carry, carry, bit_set, bit_clear, bit_test
w: u16 = 1
def main() -> None:
    global w
    clear_carry()
    w = rol_c(w)
