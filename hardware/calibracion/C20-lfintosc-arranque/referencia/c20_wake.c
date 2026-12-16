// C20 - Referencia en MPLAB XC8: tiempo desde el flanco de despertar hasta que el LFINTOSC (31 kHz) da su primer reloj, en el PIC16F887.
// Mismo montaje y mismo firmware para las dos corridas; solo cambia la palabra de configuracion (ver el README):
//   corrida A (marcador):  FOSC = INTRC_NOCLKOUT  -> RA6 es E/S y se mide RA0 (el marcador del codigo)
//   corrida B (CLKOUT):    FOSC = INTRC_CLKOUT    -> RA6 saca FOSC/4 = 7,75 kHz y se mide ese pin
// PIC: 16F887
#include <xc.h>

#ifdef CLKOUT_RUN
#pragma config FOSC = INTRC_CLKOUT
#else
#pragma config FOSC = INTRC_NOCLKOUT
#endif
#pragma config WDTE = OFF       // CRITICO: con el perro guardian el LFINTOSC no se apaga al dormir
#pragma config PWRTE = OFF
#pragma config MCLRE = ON
#pragma config CP = OFF, CPD = OFF
#pragma config BOREN = OFF      // CRITICO: sin brown-out
#pragma config IESO = OFF, FCMEN = OFF, LVP = OFF
#pragma config BOR4V = BOR21V, WRT = OFF

void main(void) {
    ANSEL = 0;
    ANSELH = 0;
    TRISA = 0;          // RA0 = marcador, RA6 = CLKOUT cuando corresponde
    PORTA = 0;
    TRISB = 0x10;       // RB4 = entrada del generador (TTL): despierta por cambio de nivel
    OPTION_REGbits.nRBPU = 1;   // sin pull-ups
    WPUB = 0;
    IOCB = 0x10;        // interrupcion por cambio solo en RB4

    // LFINTOSC como reloj del sistema: IRCF = 000 (31 kHz) y SCS = 1
    OSCCON = 0x01;

    INTCONbits.GIE = 0;         // sin vector: solo despertar
    INTCONbits.RBIE = 1;

    for (;;) {
        // esperar a que el generador este en bajo y leer PORTB para cerrar la condicion de diferencia (sin esto el cambio ya estaria "visto")
        while (PORTBbits.RB4) { }
        (void)PORTB;
        INTCONbits.RBIF = 0;
        PORTAbits.RA0 = 0;

        SLEEP();        // el LFINTOSC se apaga: WDT, BOR y PWRT estan fuera
        NOP();

        // aqui el reloj ya volvio a correr: el instante en que este pin sube es (arranque + sincronizacion + 2 ciclos de 129 us)
        PORTAbits.RA0 = 1;

        // dejar el marcador en alto el tiempo suficiente para verlo y esperar a que el generador baje
        while (PORTBbits.RB4) { }
        (void)PORTB;
        INTCONbits.RBIF = 0;
    }
}
