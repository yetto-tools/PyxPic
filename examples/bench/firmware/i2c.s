; Banco de montajes: MSSP en maestro I2C (SSPADD = 0x09, SSPCON = 0x28), pone SEN y espera.
; Equivale a examples/bench/i2c.hex. Se ensambla con:
;   pyxpic asm firmware/i2c.s -Wl,-presetVec=0h -o i2c.hex
PROCESSOR 16F887
#include <xc.inc>

CONFIG CONFIG1 = 0x3FF4
CONFIG CONFIG2 = 0x3FFF

PSECT resetVec,class=CODE,delta=2
resetVec:
    bsf STATUS,STATUS_RP0_POSN
    movlw 0xFF
    movwf TRISC                 ; 0x87: RC3 y RC4 como entradas (el maestro las maneja como colector abierto)
    movlw 0x09
    movwf SSPADD                ; 0x93: SSPADD = 9
    bcf STATUS,STATUS_RP0_POSN
    movlw 0x28
    movwf SSPCON                ; 0x14: SSPEN = 1, modo maestro I2C
    bsf STATUS,STATUS_RP0_POSN
    bsf SSPCON2,SSPCON2_SEN_POSN ; 0x91: condición Start
    bcf STATUS,STATUS_RP0_POSN
loop:
    goto loop
