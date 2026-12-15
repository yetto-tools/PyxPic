// Programa de prueba del simulador: XC8 lo compila para el 18F2550 (cases.hex) y sim.rs comprueba lo que deja en RAM.
// xc8-cc -mcpu=18F2550 -mdfp=<PIC18Fxxxx>/xc8 -O2 cases.c -o cases.hex
#include <xc.h>
#include <stdint.h>
#include <string.h>

volatile uint32_t out[24] __at(0x300);
volatile uint8_t done __at(0x2FF);

static const uint8_t table[] = {3, 1, 4, 1, 5, 9, 2, 6, 5, 3};
static volatile uint8_t a8 = 200, b8 = 100;
static volatile int16_t s16 = -1234;
static volatile uint16_t u16 = 50000;
static volatile uint32_t u32 = 3000000000UL;
static volatile int32_t s32 = -100000L;

static uint16_t fib(uint8_t n) {
    uint16_t x = 0, y = 1;
    while (n--) {
        uint16_t t = x + y;
        x = y;
        y = t;
    }
    return x;
}

static uint8_t pick(uint8_t k) {
    switch (k) {
    case 0: return 11;
    case 1: return 22;
    case 2: return 33;
    case 3: return 44;
    case 4: return 55;
    default: return 99;
    }
}

void main(void) {
    uint8_t buf[16];
    uint8_t sum = 0, i;
    uint32_t acc = 0;

    out[0] = (uint8_t)(a8 + b8);
    out[1] = (uint16_t)a8 * b8;
    out[2] = (uint32_t)(int32_t)(s16 * 7);
    out[3] = u16 / 7;
    out[4] = u16 % 7;
    out[5] = u32 / 12345;
    out[6] = (uint32_t)(s32 / 37);
    out[7] = (uint32_t)(s32 % 37);
    out[8] = u32 * 3;
    out[9] = u32 >> 5;
    out[10] = (uint32_t)(s32 >> 3);
    out[11] = u16 << 3;
    for (i = 0; i < sizeof table; i++) sum += table[i];
    out[12] = sum;
    out[13] = fib(20);
    for (i = 0; i < 7; i++) acc = acc * 10 + pick(i);
    out[14] = acc;
    memcpy(buf, "PyxPic PIC18", 13);
    out[15] = strlen((char *)buf);
    for (i = 0; buf[i]; i++) acc = (acc << 1) ^ buf[i];
    out[16] = acc;
    out[17] = (s16 < 0) + (u16 > 40000) * 2 + (s32 > 0) * 4 + (a8 >= b8) * 8;
    out[18] = (uint32_t)(int32_t)(-s16);
    done = 0xA5;
    while (1) {}
}
