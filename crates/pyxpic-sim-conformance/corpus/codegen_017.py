x: u8 = 0
y: u8 = 0
z: u8 = 0
@init_device
def configurar() -> None:
    global x, z
    x = 5
    z = x + 1
def main() -> None:
    global y, z
    y = x + 1
    z = z + 10
