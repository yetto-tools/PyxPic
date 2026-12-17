from pyxpic.bits import swap, rol_c, ror_c, clear_carry, set_carry, carry, bit_set, bit_clear, bit_test
flags: u8 = 0x04
n: u8 = 0
def main() -> None:
    global n
    if bit_test(flags, 2):
        n += 1
    if bit_test(flags, 3):
        n += 10
