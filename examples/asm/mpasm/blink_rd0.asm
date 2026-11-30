; Parpadeo de RD0 en MPASM (PIC16F887, reloj interno 4 MHz): el mismo programa que examples/asm/gpio/blink_rd0.s
        LIST    p=16F887
        #include <p16f887.inc>
        __CONFIG _CONFIG1, _INTRC_OSC_NOCLKOUT & _WDT_OFF & _PWRTE_OFF & _MCLRE_ON & _CP_OFF & _CPD_OFF & _BOR_OFF & _IESO_OFF & _FCMEN_OFF & _LVP_OFF
        __CONFIG _CONFIG2, _BOR40V & _WRT_OFF

        cblock  0x20
        C1
        C2
        C3
        endc

        org     0x0000
        goto    inicio
        org     0x0004
        retfie
inicio:
        banksel TRISD
        bcf     TRISD,0
        banksel PORTD
        bcf     PORTD,0
bucle:
        bsf     PORTD,0
        call    espera
        bcf     PORTD,0
        call    espera
        goto    bucle
espera:
        movlw   .3
        movwf   C3
        clrf    C2
        clrf    C1
d1:     decfsz  C1,f
        goto    d1
        decfsz  C2,f
        goto    d1
        decfsz  C3,f
        goto    d1
        return
        end
