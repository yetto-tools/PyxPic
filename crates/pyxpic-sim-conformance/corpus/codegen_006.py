n: u8 = 0
def main() -> None:
    global n
    i: u8 = 0
    while True:
        i += 1
        if i == 3:
            continue
        if i > 20:
            break
        n += i
