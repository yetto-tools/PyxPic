from pyxpic.bits import swap, rol_c, ror_c, clear_carry, set_carry, carry, bit_set, bit_clear, bit_test
K: Const[u8] = 1
def main() -> None:
    bit_set(K, 0)
