calls: u8 = 0
r: bool = False
q: bool = False
def touch() -> bool:
    global calls
    calls += 1
    return True
def main() -> None:
    global r, q, calls
    a: bool = False
    b: bool = True
    r = a and touch()
    q = b or touch()
    if a or touch():
        calls += 10
    if not b and touch():
        calls += 100
