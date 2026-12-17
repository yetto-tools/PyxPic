counter: u8 = 0
acc: u16 = 0
total: u16 = 0
flag: bool = False
@interrupt
def isr() -> None:
    global counter, flag
    counter += 1
    t: u8 = counter ^ 0x55
    if t > 100:
        flag = not flag
    counter += 0
def main() -> None:
    global acc, total
    for i in range(40):
        acc = acc + u16(i) + 3
        if acc > 500:
            acc = acc - 400
    total = acc ^ 0x1234
