; Banco de montajes: RB0 como salida en alto y bucle. PIC16F887, oscilador interno.
; Equivale a examples/bench/led.hex. Se ensambla con:
;   pyxpic asm firmware/led.s -Wl,-presetVec=0h -o led.hex
PROCESSOR 16F887
#include <xc.inc>

CONFIG CONFIG1 = 0x3FF4
CONFIG CONFIG2 = 0x3FFF

PSECT resetVec,class=CODE,delta=2
resetVec:
    bsf STATUS,STATUS_RP0_POSN
    bcf BANKMASK(TRISB),TRISB_TRISB0_POSN   ; RB0 como salida
    bcf STATUS,STATUS_RP0_POSN
    bsf PORTB,PORTB_RB0_POSN                ; RB0 en alto
loop:
    goto loop
