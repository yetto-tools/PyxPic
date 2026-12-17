buf: uint8[8]
k: uint8 = 5


def main() -> None:
    global k
    buf[0] = 200
    buf[0] += 100
    buf[1] = 1
    buf[1] <<= 3
    buf[2] = 0xF0
    buf[2] &= 0x3C
    buf[2] |= 1
    buf[3] = buf[2] ^ 0xFF
    buf[k] = 7
    buf[k] -= 9
    buf[4] = 3
    buf[4] *= 5
