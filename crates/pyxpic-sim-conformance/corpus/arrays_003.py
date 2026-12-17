a: uint8[5]
b: uint8[5]


def main() -> None:
    for i in range(5):
        a[i] = 0xAA
    for i in range(5):
        b[i] = i + 1
