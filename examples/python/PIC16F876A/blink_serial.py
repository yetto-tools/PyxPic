from pyxpic.device import PIC16F876A
from pyxpic.periph.gpio import RB0
from pyxpic.periph.uart import UART
from pyxpic.system.time import pause

CLOCK: Crystal
FREQUENCY: 4MHz

@init_device
def configurar() -> None:
    RB0.output()
    RB0.off()
    UART.start(baud=9600)
    pause(2000)  # espera a que el adaptador USB-UART se estabilice    


def main() -> None:    
    UART.write_text("Hola desde el PIC16F876A\r\n")
    while True:
        if UART.overrun():
            UART.clear_overrun()
        dato: uint8 = UART.read()
        if dato == 49:      # '1'
            RB0.on()
            UART.write_text(f"LED encendido\r\n")
        if dato == 48:      # '0'
            RB0.off()
            UART.write_text(f"LED apagado\r\n")
        UART.write(dato)

