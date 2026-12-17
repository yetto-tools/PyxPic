r: u8 = 0
def main() -> None:
    global r
    a: u8 = 252
    b: u8 = 105
    while a != b:
        if a > b:
            a -= b
        else:
            b -= a
    r = a
