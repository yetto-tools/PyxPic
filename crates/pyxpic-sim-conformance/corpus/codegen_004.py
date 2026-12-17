r1: u8 = 0
r2: u16 = 0
r3: i16 = 0
r4: bool = False
def add(a: u8, b: u8) -> u8:
    return a + b
def widen(a: u8, b: u8) -> u16:
    return u16(a) + u16(b) + 300
def neg(a: i16) -> i16:
    return -a
def lt(a: i16, b: i16) -> bool:
    return a < b
def main() -> None:
    global r1, r2, r3, r4
    r1 = add(200, 100)
    r2 = widen(r1, 7)
    r3 = neg(i16(r2))
    r4 = lt(r3, -500)
