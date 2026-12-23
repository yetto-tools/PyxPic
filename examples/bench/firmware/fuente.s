; Banco de montajes: cuenta sin parar en 0x20 para ver cuánta ejecución sobrevive a un escalón de carga.
; Equivale a examples/bench/fuente.hex. Se ensambla con:
;   pyxpic asm firmware/fuente.s -Wl,-presetVec=0h -o fuente.hex
PROCESSOR 16F887
#include <xc.inc>

CONFIG CONFIG1 = 0x3FD4
CONFIG CONFIG2 = 0x3FFF

PSECT resetVec,class=CODE,delta=2
resetVec:
    incf 0x20,f
    goto resetVec
