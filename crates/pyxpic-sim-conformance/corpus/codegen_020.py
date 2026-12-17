K: Const[u32] = 4_000_000
x: u8 = 0
def main() -> None:
    global x
    x = u8(K >> 18)
