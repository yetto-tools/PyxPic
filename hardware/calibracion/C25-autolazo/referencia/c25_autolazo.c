// C25 - Referencia en MPLAB XC8: el PIC16F887 se mide a si mismo con tres puentes (sin instrumentos, solo un USB-serie).
// Resuelve lo que el datasheet no dice y el simulador supone (docs/simulador-lagunas.md: L35, L25, L31).
//
// Montaje (5 V, 4 MHz interno):  RC6 (TX) y RB1 al mismo nudo que RC7 (RX);  RC5 (SDO) con RC4 (SDI);  RB2 al aire (sin pull-up).
// El USB-serie solo ESCUCHA en RC6 (9600 8N1). Lo que el chip se manda a si mismo (ruptura, 0x55...) tambien pasa por ese cable: el receptor sincroniza con A5 5A.
// Cada informe:  A5 5A id n d0..d(n-1)   (n = numero de bytes de datos)
//   id 1  SENDB, TX9 = 0 : RCSTA, RCREG, PIR1, TXSTA                      (ruptura recibida por el propio chip, CREN = 1, RX9 = 0)
//   id 2  SENDB, TX9 = 1 : RCSTA, RCREG, PIR1, TXSTA                      (RX9 = 1)
//   id 3  ABDEN: variante, SPBRG, SPBRGH, BAUDCTL, PIR1, RCREG            (variante 0..3: bit de 1024/1056/1088/1120 us; 0,1 con CREN = 1 y 2,3 con CREN = 0; BRGH = 0, BRG16 = 0 -> reloj de 128 us)
//   id 4  WUE: variante, PIR1 en la ruptura, BAUDCTL en la ruptura, BAUDCTL tras la ruptura, PIR1 tras la ruptura, RCREG   (variante 0 con CREN = 1, 1 con CREN = 0)
//   id 5  SPI: SSPBUF, SSPSTAT, SSPCON, PIR1 con BF = 1 al terminar el segundo byte   (se mandan 0x11 y 0x22 sin leer entre medias)
//   id 6  RMW sobre RB2 flotante: 8 pares (latch de RB2 antes, latch tras PORTB ^= 4; el latch se lee poniendo el pin de salida un instante)
// PIC: 16F887
#include <xc.h>

#pragma config FOSC = INTRC_NOCLKOUT, WDTE = OFF, PWRTE = OFF, MCLRE = ON, CP = OFF, CPD = OFF
#pragma config BOREN = OFF, IESO = OFF, FCMEN = OFF, LVP = OFF, BOR4V = BOR21V, WRT = OFF

#define _XTAL_FREQ 4000000

static void vacia_rx(void) {
    volatile unsigned char d;
    d = RCREG;
    d = RCREG;
    d = RCREG;
}

static void tx(unsigned char b) {
    while (!TXSTAbits.TRMT) { }
    TXREG = b;
}

static void inicio_informe(unsigned char id, unsigned char n) {
    TXSTA = 0x24;
    RCSTA = 0x80;            // receptor apagado mientras informa
    SPBRG = 25;
    SPBRGH = 0;
    BAUDCTL = 0;
    __delay_ms(5);
    tx(0xA5);
    tx(0x5A);
    tx(id);
    tx(n);
}

static void fin_informe(void) {
    while (!TXSTAbits.TRMT) { }
    TXSTA = 0;
    __delay_ms(20);
}

static void a_9600(void) {
    RCSTA = 0;
    TXSTA = 0;
    BAUDCTL = 0;
    SPBRG = 25;
    SPBRGH = 0;
    TXSTA = 0x24;
}

// ---------------------------------------------------------------- 1 y 2: ruptura enviada y recibida por el propio chip
static void sendb(unsigned char nueve) {
    unsigned char rcsta, rcreg, pir1, txsta;
    a_9600();
    TXSTAbits.TX9 = nueve;
    RCSTA = nueve ? 0xD0 : 0x90;      // SPEN, CREN, RX9 segun el caso
    vacia_rx();
    TXSTAbits.SENDB = 1;
    TXREG = 0xFF;                      // el valor se ignora
    while (!TXSTAbits.TRMT) { }
    __delay_us(300);
    rcsta = RCSTA; rcreg = RCREG; pir1 = PIR1; txsta = TXSTA;
    inicio_informe(nueve ? 2 : 1, 4);
    tx(rcsta); tx(rcreg); tx(pir1); tx(txsta);
    fin_informe();
}

// ---------------------------------------------------------------- bit-bang por RB1 (a 4 MHz el ciclo es 1 us)
#define NIVEL(l) (PORTBbits.RB1 = (l))
#define SEND55(nombre, us) \
    static void nombre(void) { \
        NIVEL(0); __delay_us(us); NIVEL(1); __delay_us(us); NIVEL(0); __delay_us(us); NIVEL(1); __delay_us(us); \
        NIVEL(0); __delay_us(us); NIVEL(1); __delay_us(us); NIVEL(0); __delay_us(us); NIVEL(1); __delay_us(us); \
        NIVEL(0); __delay_us(us); NIVEL(1); /* parada: la linea queda en 1 */ \
    }
SEND55(send55_a, 1024)
SEND55(send55_b, 1056)
SEND55(send55_c, 1088)
SEND55(send55_d, 1120)

static void rb1_salida(void) { PORTBbits.RB1 = 1; TRISBbits.TRISB1 = 0; }
static void rb1_suelta(void) { TRISBbits.TRISB1 = 1; }

static void abd(unsigned char v) {
    unsigned char spbrg, spbrgh, baudctl, pir1, rcreg;
    RCSTA = 0; TXSTA = 0;
    SPBRG = 77; SPBRGH = 0x12;         // valores que se sobrescriben
    BAUDCTL = 0;                       // BRG16 = 0, BRGH = 0 (TXSTA = 0): reloj de autobaudios FOSC/512 = 128 us
    RCSTA = (v < 2) ? 0x90 : 0x80;     // SPEN y CREN, o solo SPEN
    vacia_rx();
    PIR1bits.RCIF = 0;
    rb1_salida();
    __delay_ms(5);
    BAUDCTLbits.ABDEN = 1;
    __delay_us(200);
    switch (v) { case 0: send55_a(); break; case 1: send55_b(); break; case 2: send55_c(); break; default: send55_d(); }
    __delay_ms(3);
    spbrg = SPBRG; spbrgh = SPBRGH; baudctl = BAUDCTL; pir1 = PIR1; rcreg = RCREG;
    rb1_suelta();
    inicio_informe(3, 6);
    tx(v); tx(spbrg); tx(spbrgh); tx(baudctl); tx(pir1); tx(rcreg);
    fin_informe();
}

// ---------------------------------------------------------------- despertar por ruptura (sin dormir): bit de 104 us, ruptura de 13 bits
static void wue(unsigned char v) {
    unsigned char p1a, b1, b2, p1b, rcreg;
    RCSTA = 0; TXSTA = 0;
    SPBRG = 25; SPBRGH = 0;
    TXSTAbits.BRGH = 1;
    BAUDCTL = 0;
    RCSTA = v == 0 ? 0x90 : 0x80;
    vacia_rx();
    PIR1bits.RCIF = 0;
    rb1_salida();
    __delay_ms(5);
    BAUDCTLbits.WUE = 1;
    __delay_us(50);
    NIVEL(0);
    __delay_us(300);                   // ya cayo la linea
    p1a = PIR1; b1 = BAUDCTL;
    __delay_us(1100);                  // hasta 13 bits (1352 us) menos lo gastado
    __delay_us(100);
    NIVEL(1);
    __delay_us(60);
    b2 = BAUDCTL; p1b = PIR1; rcreg = RCREG;
    rb1_suelta();
    inicio_informe(4, 6);
    tx(v); tx(p1a); tx(b1); tx(b2); tx(p1b); tx(rcreg);
    fin_informe();
}

// ---------------------------------------------------------------- SPI maestro con BF = 1
static void spi_bf(void) {
    unsigned char b, st, con, p1;
    TRISCbits.TRISC5 = 0; TRISCbits.TRISC4 = 1; TRISCbits.TRISC3 = 0;
    SSPCON = 0x00;
    SSPSTAT = 0x00;
    SSPCON = 0x20;                     // SSPEN, maestro FOSC/4
    PIR1bits.SSPIF = 0;
    SSPBUF = 0x11;
    while (!PIR1bits.SSPIF) { }
    PIR1bits.SSPIF = 0;                // BF = 1: no se lee SSPBUF
    SSPBUF = 0x22;
    while (!PIR1bits.SSPIF) { }
    st = SSPSTAT; con = SSPCON; p1 = PIR1; b = SSPBUF;   // SSPBUF se lee al final: leerlo borra BF
    SSPCON = 0;
    inicio_informe(5, 4);
    tx(b); tx(st); tx(con); tx(p1);
    fin_informe();
}

// ---------------------------------------------------------------- lectura-modificacion-escritura sobre un pin flotante
static void rmw_flotante(void) {
    unsigned char res[16], i;
    ANSELH = 0;
    TRISBbits.TRISB2 = 1;
    for (i = 0; i < 8; i++) {
        PORTBbits.RB2 = i & 1;            // con RB2 de entrada la escritura solo llega al latch
        TRISBbits.TRISB2 = 0; res[2 * i] = PORTBbits.RB2; TRISBbits.TRISB2 = 1;      // se ve el latch poniendo el pin de salida un instante
        PORTB ^= 0x04;                    // lectura-modificacion-escritura: lee el PIN (flotante), escribe el latch
        TRISBbits.TRISB2 = 0; res[2 * i + 1] = PORTBbits.RB2; TRISBbits.TRISB2 = 1;
        __delay_ms(1);
    }
    inicio_informe(6, 16);
    for (i = 0; i < 16; i++) tx(res[i]);
    fin_informe();
}

void main(void) {
    ANSEL = 0; ANSELH = 0;
    TRISC = 0x90 | 0x80 | 0x40;        // RC7 (RX) y RC6 (TX, lo fija el EUSART) como entradas; RC4 (SDI) entrada
    TRISB = 0xFF;
    WPUB = 0;
    OPTION_REGbits.nRBPU = 1;
    INTCON = 0;
    for (;;) {
        sendb(0);
        sendb(1);
        for (unsigned char v = 0; v < 4; v++) abd(v);
        wue(0);
        wue(1);
        spi_bf();
        rmw_flotante();
        __delay_ms(500);
    }
}
