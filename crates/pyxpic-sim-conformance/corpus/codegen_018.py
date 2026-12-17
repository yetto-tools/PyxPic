from pyxpic.periph.gpio import RD0
ready: u8 = 0
def prepara() -> u8:
    return 3
@init_device
def configurar() -> None:
    global ready
    RD0.output()
    ready = prepara()
def main() -> None:
    RD0.value(ready)
