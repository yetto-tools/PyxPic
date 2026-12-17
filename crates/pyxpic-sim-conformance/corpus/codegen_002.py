r: u16 = 0
def main() -> None:
    global r
    a: u16 = 0
    b: u16 = 1
    for i in range(24):
        t: u16 = a + b
        a = b
        b = t
    r = a
