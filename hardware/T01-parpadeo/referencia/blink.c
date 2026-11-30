// T01 - Referencia en MPLAB XC8: LED en RD0, 500 ms encendido y 500 ms apagado, INTOSC a 4 MHz.
// PIC16F887. Mismo comportamiento que ../pyxpic/blink.py. Se compila y se graba ANTES de la version PyxPic.
#include <xc.h>

#pragma config FOSC = INTRC_NOCLKOUT, WDTE = OFF, PWRTE = OFF, MCLRE = ON, CP = OFF, CPD = OFF
#pragma config BOREN = OFF, IESO = OFF, FCMEN = OFF, LVP = OFF, BOR4V = BOR40V, WRT = OFF

#define _XTAL_FREQ 4000000

void main(void) {
    OSCCONbits.IRCF = 0b110;   // 4 MHz
    ANSEL = 0;
    ANSELH = 0;
    TRISDbits.TRISD0 = 0;
    for (;;) {
        PORTDbits.RD0 = 1;
        __delay_ms(500);
        PORTDbits.RD0 = 0;
        __delay_ms(500);
    }
}
