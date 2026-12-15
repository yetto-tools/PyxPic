// Blink en PIC18F2550: LED en RB0 (pin 21) y en RA5 (pin 7), cristal de 20 MHz. Se compila con XC8.
#pragma config FOSC = HS
#pragma config PLLDIV = 5
#pragma config CPUDIV = OSC1_PLL2
#pragma config FCMEN = OFF
#pragma config IESO = OFF
#pragma config PWRT = ON
#pragma config BOR = ON
#pragma config WDT = OFF
#pragma config MCLRE = ON
#pragma config PBADEN = OFF
#pragma config LVP = OFF
#pragma config XINST = OFF

#include <xc.h>

#define _XTAL_FREQ 20000000UL

void main(void) {
    ADCON1 = 0x0F;          // todos los pines digitales (RA5 es AN4)
    TRISBbits.TRISB0 = 0;
    TRISAbits.TRISA5 = 0;
    LATBbits.LATB0 = 0;
    LATAbits.LATA5 = 0;
    while (1) {
        LATBbits.LATB0 ^= 1;
        LATAbits.LATA5 ^= 1;
        __delay_ms(500);
    }
}
