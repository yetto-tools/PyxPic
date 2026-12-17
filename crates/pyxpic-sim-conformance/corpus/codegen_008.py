s: u16 = 0
def main() -> None:
    global s
    for i in range(0, 255, 10):
        s += u16(i)
