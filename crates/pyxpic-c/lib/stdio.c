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

/* Las `n` cifras significativas (1 a 9) de v > 0, redondeadas, en `out`; devuelve el exponente decimal de la primera. */
static int8_t sigdigits(float v, uint8_t n, char *out) {
    int8_t e = 0;
    uint32_t m;
    uint32_t limit = 1;
    float scale = 1.0f;
    uint8_t i;
    while (v >= 100000000.0f) { v = v / 100000000.0f; e += 8; }
    while (v >= 10.0f) { v = v / 10.0f; e++; }
    while (v < 0.00000001f) { v = v * 100000000.0f; e -= 8; }
    while (v < 1.0f) { v = v * 10.0f; e--; }
    for (i = 1; i < n; i++) { scale = scale * 10.0f; limit = limit * 10; }
    m = (uint32_t)(v * scale + 0.5f);
    if (m >= limit * 10) { m = m / 10; e++; }
    for (i = n; i > 0; i--) { out[i - 1] = '0' + (uint8_t)(m % 10); m = m / 10; }
    return e;
}

/* nan e inf, y el signo; devuelve 1 si `v` ya quedo escrito (nan o inf) y deja en `*v` el valor absoluto */
static uint8_t special(float *v) {
    if (*v != *v) { __out('n'); __out('a'); __out('n'); return 1; }
    if (*v < 0) { __out('-'); *v = -*v; }
    if (*v > 3.4028234e38f) { __out('i'); __out('n'); __out('f'); return 1; }
    return 0;
}

static void exponent(int8_t e, uint8_t upper) {
    uint8_t a;
    __out(upper ? 'E' : 'e');
    if (e < 0) { __out('-'); a = (uint8_t)(-e); } else { __out('+'); a = (uint8_t)e; }
    __out('0' + a / 10);
    __out('0' + a % 10);
}

/* %e: d.ddde+XX con `decimals` cifras decimales (las cifras mas alla de la novena salen como ceros) */
void __pr_float_e(float v, uint8_t decimals, uint8_t upper) {
    char d[10];
    int8_t e = 0;
    uint8_t n = decimals >= 9 ? 9 : decimals + 1;
    uint8_t i;
    if (special(&v)) return;
    if (v == 0) { for (i = 0; i < n; i++) d[i] = '0'; } else { e = sigdigits(v, n, d); }
    __out(d[0]);
    if (decimals) {
        __out('.');
        for (i = 1; i < n; i++) __out(d[i]);
        for (i = n; i <= decimals; i++) __out('0');
    }
    exponent(e, upper);
}

/* %g: `prec` cifras significativas, en %e o en %f segun el exponente, sin ceros finales */
void __pr_float_g(float v, uint8_t prec, uint8_t upper) {
    char d[10];
    int8_t e = 0;
    uint8_t last;
    uint8_t i;
    if (prec == 0) prec = 1;
    if (prec > 9) prec = 9;
    if (special(&v)) return;
    if (v == 0) { for (i = 0; i < prec; i++) d[i] = '0'; } else { e = sigdigits(v, prec, d); }
    last = 0;
    for (i = 0; i < prec; i++) if (d[i] != '0') last = i;
    if (e < -4 || e >= (int8_t)prec) {
        __out(d[0]);
        if (last) { __out('.'); for (i = 1; i <= last; i++) __out(d[i]); }
        exponent(e, upper);
    } else if (e >= 0) {
        for (i = 0; i <= (uint8_t)e; i++) __out(i < prec ? d[i] : '0');
        if (last > (uint8_t)e) { __out('.'); for (i = (uint8_t)e + 1; i <= last; i++) __out(d[i]); }
    } else {
        __out('0');
        __out('.');
        for (i = 0; i < (uint8_t)(-e - 1); i++) __out('0');
        for (i = 0; i <= last; i++) __out(d[i]);
    }
}
