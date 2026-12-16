// C21 - Referencia en MPLAB XC8: frecuencia del HFINTOSC en funcion de OSCTUNE (TUN<4:0>), PIC16F887, medida en CLKOUT (RA6).
// El valor de OSCTUNE se elige con puentes en RB0..RB4 (pull-up interno activado: sin puente = 1; puente a GND = 0): OSCTUNE = PORTB & 0x1F, continuamente.
// Se cambia el puente, se espera a que el DSO3D12 estabilice la lectura de frecuencia y se anota.
// PIC: 16F887
#include <xc.h>

#pragma config FOSC = INTRC_CLKOUT      // RA6 = FOSC/4 = 1 MHz a 4 MHz
#pragma config WDTE = OFF, PWRTE = OFF, MCLRE = ON, CP = OFF, CPD = OFF
#pragma config BOREN = OFF, IESO = OFF, FCMEN = OFF, LVP = OFF
#pragma config BOR4V = BOR21V, WRT = OFF

void main(void) {
    ANSEL = 0;
    ANSELH = 0;
    TRISA = 0x80;
    TRISB = 0xFF;
    OPTION_REGbits.nRBPU = 0;   // pull-ups de PORTB habilitados
    WPUB = 0x1F;                // en RB0..RB4
    OSCCON = 0x61;              // IRCF = 110 (4 MHz), SCS = 1
    for (;;) {
        OSCTUNE = PORTB & 0x1F;
    }
}
