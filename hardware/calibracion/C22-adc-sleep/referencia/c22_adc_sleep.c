// C22 - Referencia en MPLAB XC8: que hace el ADC del PIC16F887 con un SLEEP en medio de una conversion.
// Resuelve lo que DS40001291H 9.2.4 no dice: en que estado queda GO/DONE tras el aborto, y si el modulo vuelve a convertir.
// Cuatro escenarios; tras cada despertar manda por UART (9600 8N1, TX = RC6) los bytes  [escenario, ADCON0, ADRESH, ADRESL, PIR1]  y el escenario siguiente.
//   1: reloj FOSC/8, SLEEP con la conversion en curso, despierta por cambio en RB4
//   2: reloj FRC, SLEEP con la conversion en curso, ADIE = 0 (el modulo se apaga al terminar), despierta por cambio en RB4
//   3: como 2 pero con ADIE = 1 y PEIE = 1 (despierta al terminar)
//   4: reloj FOSC/8, GO y a los pocos ciclos GO = 0 (aborto por programa) y se pide otra conversion de inmediato
// PIC: 16F887
#include <xc.h>

#pragma config FOSC = INTRC_NOCLKOUT, WDTE = OFF, PWRTE = OFF, MCLRE = ON, CP = OFF, CPD = OFF
#pragma config BOREN = OFF, IESO = OFF, FCMEN = OFF, LVP = OFF, BOR4V = BOR21V, WRT = OFF

#define _XTAL_FREQ 4000000

static void tx(unsigned char b) {
    while (!TXSTAbits.TRMT) { }
    TXREG = b;
}

static void informe(unsigned char escenario) {
    tx(0xA5);                // marca de sincronismo
    tx(escenario);
    tx(ADCON0);
    tx(ADRESH);
    tx(ADRESL);
    tx(PIR1);
}

static void espera_flanco_rb4(void) {
    // PORTB se lee para cerrar la condicion de diferencia; despierta cuando RB4 cambia
    (void)PORTB;
    INTCONbits.RBIF = 0;
    INTCONbits.RBIE = 1;
    SLEEP();
    NOP();
    INTCONbits.RBIE = 0;
    INTCONbits.RBIF = 0;
}

void main(void) {
    ANSEL = 0x01;            // AN0 analogico, el resto digital
    ANSELH = 0;
    TRISA = 0x01;            // RA0 = entrada analogica (poner ahi una tension fija, p. ej. VDD/2 con un divisor)
    TRISB = 0x10;
    IOCB = 0x10;
    OPTION_REGbits.nRBPU = 1;
    WPUB = 0;
    SPBRG = 25;              // 9600 a 4 MHz con BRGH = 1
    TXSTA = 0x24;            // TXEN = 1, BRGH = 1
    RCSTA = 0x80;            // SPEN = 1
    INTCONbits.GIE = 0;

    for (unsigned char escenario = 1;; escenario = escenario % 4 + 1) {
        ADRESH = 0x5A;       // valor centinela: si no cambia, no hubo resultado nuevo
        ADRESL = 0x5A;
        PIR1bits.ADIF = 0;
        PIE1bits.ADIE = (escenario == 3);
        INTCONbits.PEIE = (escenario == 3);
        ADCON1 = 0;          // justificado a la izquierda, VDD/VSS
        ADCON0 = (escenario == 2 || escenario == 3) ? 0xC1 : 0x41;   // CHS = 0; ADCS = 11 (FRC) o 01 (FOSC/8); ADON = 1
        __delay_us(50);      // adquisicion
        ADCON0bits.GO_nDONE = 1;
        if (escenario == 4) {
            NOP(); NOP(); NOP();
            ADCON0bits.GO_nDONE = 0;     // aborto por programa
            ADCON0bits.GO_nDONE = 1;     // y otra conversion de inmediato
            __delay_ms(2);
        } else {
            espera_flanco_rb4();
            __delay_ms(2);               // da tiempo a que una conversion FRC termine antes de informar
        }
        informe(escenario);
        ADCON0 = 0;
        __delay_ms(300);
    }
}
