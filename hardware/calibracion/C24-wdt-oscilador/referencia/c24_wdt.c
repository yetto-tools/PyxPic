// C24 - Referencia en MPLAB XC8: periodo real del perro guardian y frecuencia real del HFINTOSC del PIC16F887 (para la dispersion entre chips).
// Medida 1 (WDT): RA0 conmuta una vez por cada reinicio del perro guardian; el periodo de RA0 es el doble del periodo del WDT. Se mide en el DSO3D12.
// Medida 2 (oscilador): con CLKOUT (INTRC_CLKOUT) RA6 saca FOSC/4; se mide con la frecuencia automatica del DSO3D12. Se elige con -DCLKOUT_RUN.
// PIC: 16F887
#include <xc.h>

#ifdef CLKOUT_RUN
#pragma config FOSC = INTRC_CLKOUT
#else
#pragma config FOSC = INTRC_NOCLKOUT
#endif
#pragma config WDTE = ON, PWRTE = OFF, MCLRE = ON, CP = OFF, CPD = OFF
#pragma config BOREN = OFF, IESO = OFF, FCMEN = OFF, LVP = OFF, BOR4V = BOR21V, WRT = OFF

// `__persistent`: el arranque de XC8 no la borra, y la RAM de usuario se conserva en un reinicio por el perro guardian
static volatile __persistent unsigned char estado;

void main(void) {
    ANSEL = 0;
    ANSELH = 0;
    TRISA = 0;
    OSCCON = 0x61;                 // 4 MHz, reloj interno
    // preescalador del WDT: OPTION_REG<3> = 1 lo asigna al WDT; PS<2:0> = 000 (1:1) -> periodo nominal 512 / 31 kHz = 16,5 ms
    OPTION_REG = 0x08;
    WDTCON = 0x08;                 // WDTPS = 0100 (1:512), SWDTEN = 0

    if (!STATUSbits.nTO) {
        estado = (unsigned char)~estado;       // reinicio por el perro guardian: conmuta
    } else {
        estado = 0;                            // encendido normal
    }
    PORTAbits.RA0 = estado & 1;
    for (;;) { }                               // sin CLRWDT: el perro guardian reinicia
}
