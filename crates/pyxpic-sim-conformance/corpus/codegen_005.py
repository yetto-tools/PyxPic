r: u16 = 0
def sq3(n: u8) -> u16:
    return u16(n) + u16(n) + u16(n)
def pick(n: u8) -> u16:
    if n > 10:
        return sq3(n)
    if n == 0:
        return 1000
    return sq3(n) + 1
def main() -> None:
    global r
    for i in range(15):
        r += pick(i)
