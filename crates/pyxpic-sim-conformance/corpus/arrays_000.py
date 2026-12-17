buf: uint8[16]
total: uint16 = 0
first: uint8 = 99
last: uint8 = 99


def main() -> None:
    global total, first, last
    first = buf[3]
    for i in range(16):
        buf[i] = i * 3
    for i in range(16):
        total += uint16(buf[i])
    last = buf[15]
    buf[0] = 200
