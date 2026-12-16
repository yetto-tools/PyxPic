// C23 - Referencia en MPLAB XC8: tension de salida de un pin del PIC16F887 con carga resistiva (curva VOH/VOL de verdad).
// RA0 en alto de forma continua (VOH) o en bajo (VOL), segun RB0: RB0 = 1 -> RA0 sale 1; RB0 = 0 -> RA0 sale 0. Resistencia de carga a GND (VOH) o a VDD (VOL).
// Se cambia la resistencia, se espera a que el multimetro del DSO3D12 se estabilice y se anota la tension.
// PIC: 16F887
#include <xc.h>

#pragma config FOSC = INTRC_NOCLKOUT, WDTE = OFF, PWRTE = OFF, MCLRE = ON, CP = OFF, CPD = OFF
#pragma config BOREN = OFF, IESO = OFF, FCMEN = OFF, LVP = OFF, BOR4V = BOR21V, WRT = OFF

void main(void) {
    ANSEL = 0;
    ANSELH = 0;
    TRISA = 0xFE;            // RA0 salida
    TRISB = 0xFF;            // RB0 entrada (con un puente a VDD o a GND se elige el nivel)
    OPTION_REGbits.nRBPU = 1;
    WPUB = 0;
    for (;;) {
        PORTAbits.RA0 = PORTBbits.RB0;
    }
}
