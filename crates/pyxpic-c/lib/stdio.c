/* Biblioteca de C de PyxPic: lo que usan printf, sprintf y puts (el compilador los expande; ver docs/plan-c.md). La salida va a `putch`, o a un
   arreglo si se llamo a __obegin(buf). No es reentrante: no se usa a la vez desde main y desde la interrupcion. */
#include <stdint.h>
#include <stddef.h>
#include <stdio.h>
#include <stdarg.h>

#define F_SIGNED 1
#define F_UPPER 2
#define F_ZERO 4
#define F_LEFT 8
#define F_HEX 16

static char *sink;
static unsigned int count;
/* con limite (snprintf) se guardan como mucho `limit - 1` caracteres y se sigue contando; 0 = sin limite */
static unsigned int limit;

void __obegin(char *buf) { sink = buf; count = 0; limit = 0; }
void __obegin_n(char *buf, unsigned int n) { sink = buf; count = 0; limit = n; }

void __out(char c) {
    if (sink) { if (!limit || count + 1 < limit) { *sink = c; sink++; } } else { putch(c); }
    count++;
}

unsigned int __oend(void) {
    if (sink) { *sink = 0; sink = 0; }
    return count;
}

void __pr_str_m(char *s) { while (*s) { __out(*s); s++; } }
void __pr_str_r(const char *s) { uint8_t i = 0; while (s[i]) { __out(s[i]); i++; } }
void __puts_m(char *s) { __obegin(0); __pr_str_m(s); __out('\n'); __oend(); }
void __puts_r(const char *s) { __obegin(0); __pr_str_r(s); __out('\n'); __oend(); }

void __pr_num(unsigned long v, unsigned char flags, unsigned char width) {
    char buf[11];
    uint8_t n = 0;
    uint8_t neg = 0;
    uint8_t pad = 0;
    uint8_t base = (flags & F_HEX) ? 16 : 10;
    if ((flags & F_SIGNED) && (long)v < 0) { neg = 1; v = -v; }
    do {
        uint8_t d = (uint8_t)(v % base);
        v = v / base;
        buf[n] = d < 10 ? '0' + d : ((flags & F_UPPER) ? 'A' : 'a') + d - 10;
        n++;
    } while (v);
    if (width > n + neg) pad = width - n - neg;
    if (!(flags & F_LEFT) && !(flags & F_ZERO)) { while (pad) { __out(' '); pad--; } }
    if (neg) __out('-');
    if (!(flags & F_LEFT) && (flags & F_ZERO)) { while (pad) { __out('0'); pad--; } }
    while (n) { n--; __out(buf[n]); }
    if (flags & F_LEFT) { while (pad) { __out(' '); pad--; } }
}

/* %f: `decimals` cifras decimales, redondeadas */
void __pr_float(float v, unsigned char decimals) {
    uint32_t ip;
    float frac;
    float scale = 0.5f;
    uint8_t i;
    uint8_t d;
    if (v != v) { __out('n'); __out('a'); __out('n'); return; }
    if (v < 0) { __out('-'); v = -v; }
    if (v >= 4294967040.0f) { __out('i'); __out('n'); __out('f'); return; }
    for (i = 0; i < decimals; i++) scale = scale / 10.0f;
    v = v + scale;
    ip = (uint32_t)v;
    __pr_num(ip, 0, 0);
    if (decimals) {
        __out('.');
        frac = v - (float)ip;
        for (i = 0; i < decimals; i++) {
            frac = frac * 10.0f;
            d = (uint8_t)frac;
            __out('0' + d);
            frac = frac - (float)d;
        }
    }
}
