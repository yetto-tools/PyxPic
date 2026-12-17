from pyxpic.bits import swap, rol_c, ror_c, clear_carry, set_carry, carry, bit_set, bit_clear, bit_test
w: u16 = 0
b: u8 = 0xFF
t1: bool = False
t2: bool = False
t3: bool = False
loc: u8 = 0
def main() -> None:
    global w, b, t1, t2, t3, loc
    bit_set(w, 0)
    bit_set(w, 10)
    bit_set(w, 15)
    bit_clear(w, 0)
    bit_clear(b, 7)
    bit_clear(b, 0)
    t1 = bit_test(w, 10)
    t2 = bit_test(w, 9)
    t3 = bit_test(b, 7)
    x: u8 = 0
    bit_set(x, 3)
    bit_set(x, 5)
    loc = x
