/* Biblioteca de C de PyxPic: punto flotante por software, IEEE-754 de 32 bits (float y double son lo mismo en estos PIC, como en XC8 con
   -mdouble=32). Un float viaja como sus 32 bits en un unsigned long. Redondeo al par mas cercano; los subnormales se tratan como cero y un
   desborde da infinito. El compilador convierte cada operacion con float en una llamada a estas funciones (no hace falta incluir nada). */
#include <stdint.h>

#define SIGNBIT 0x80000000UL
#define QNAN 0x7FC00000UL
#define INF 0x7F800000UL

static uint32_t pack(uint32_t sign, int16_t e, uint32_t m) {
    if (e >= 255) return sign | INF;
    if (e <= 0) return sign;
    return sign | ((uint32_t)e << 23) | (m & 0x7FFFFFUL);
}

uint32_t __fadd(uint32_t a, uint32_t b) {
    uint32_t sa = a & SIGNBIT;
    uint32_t sb = b & SIGNBIT;
    int16_t ea = (int16_t)((a >> 23) & 0xFF);
    int16_t eb = (int16_t)((b >> 23) & 0xFF);
    uint32_t ma = a & 0x7FFFFFUL;
    uint32_t mb = b & 0x7FFFFFUL;
    uint32_t t;
    uint32_t sticky;
    uint32_t rnd;
    int16_t et;
    int16_t d;
    if (ea == 255) {
        if (ma) return a | 0x400000UL;
        if (eb == 255 && mb) return b | 0x400000UL;
        if (eb == 255 && sa != sb) return QNAN;
        return a;
    }
    if (eb == 255) return b | (mb ? 0x400000UL : 0);
    if (ea == 0) {
        if (eb == 0) return sa & sb;
        return b;
    }
    if (eb == 0) return a;
    ma |= 0x800000UL;
    mb |= 0x800000UL;
    if (ea < eb || (ea == eb && ma < mb)) {
        t = ma; ma = mb; mb = t;
        t = sa; sa = sb; sb = t;
        et = ea; ea = eb; eb = et;
    }
    d = ea - eb;
    ma <<= 3;
    mb <<= 3;
    if (d > 0) {
        sticky = 0;
        while (d > 0 && mb) {
            sticky |= mb & 1;
            mb >>= 1;
            d--;
        }
        mb |= sticky;
    }
    if (sa == sb) {
        ma += mb;
        if (ma & 0x8000000UL) {
            sticky = ma & 1;
            ma = (ma >> 1) | sticky;
            ea++;
        }
    } else {
        ma -= mb;
        if (ma == 0) return 0;
        while (!(ma & 0x4000000UL)) {
            ma <<= 1;
            ea--;
        }
    }
    rnd = ma & 7;
    ma >>= 3;
    if (rnd > 4 || (rnd == 4 && (ma & 1))) ma++;
    if (ma & 0x1000000UL) {
        ma >>= 1;
        ea++;
    }
    return pack(sa, ea, ma);
}

uint32_t __fsub(uint32_t a, uint32_t b) { return __fadd(a, b ^ SIGNBIT); }

uint32_t __fmul(uint32_t a, uint32_t b) {
    uint32_t s = (a ^ b) & SIGNBIT;
    int16_t ea = (int16_t)((a >> 23) & 0xFF);
    int16_t eb = (int16_t)((b >> 23) & 0xFF);
    uint32_t ma = a & 0x7FFFFFUL;
    uint32_t mb = b & 0x7FFFFFUL;
    uint32_t low, hi, m, rem, half;
    int16_t e;
    uint8_t i;
    if (ea == 255 || eb == 255) {
        if ((ea == 255 && ma) || (eb == 255 && mb)) return QNAN;
        if (ea == 0 || eb == 0) return QNAN;
        return s | INF;
    }
    if (ea == 0 || eb == 0) return s;
    ma |= 0x800000UL;
    mb |= 0x800000UL;
    /* producto de 48 bits en hi:low (24 bits cada uno), por desplazamiento y suma */
    low = mb;
    hi = 0;
    for (i = 0; i < 24; i++) {
        if (low & 1) hi += ma;
        low = (low >> 1) | ((hi & 1) << 23);
        hi >>= 1;
    }
    e = ea + eb - 127;
    if (hi & 0x800000UL) {
        m = hi;
        rem = low;
        half = 0x800000UL;
        e++;
    } else {
        m = (hi << 1) | (low >> 23);
        rem = low & 0x7FFFFFUL;
        half = 0x400000UL;
    }
    if (rem > half || (rem == half && (m & 1))) m++;
    if (m & 0x1000000UL) {
        m >>= 1;
        e++;
    }
    return pack(s, e, m);
}

uint32_t __fdiv(uint32_t a, uint32_t b) {
    uint32_t s = (a ^ b) & SIGNBIT;
    int16_t ea = (int16_t)((a >> 23) & 0xFF);
    int16_t eb = (int16_t)((b >> 23) & 0xFF);
    uint32_t ma = a & 0x7FFFFFUL;
    uint32_t mb = b & 0x7FFFFFUL;
    uint32_t num, q;
    int16_t e;
    int16_t i;
    if ((ea == 255 && ma) || (eb == 255 && mb)) return QNAN;
    if (ea == 255) {
        if (eb == 255) return QNAN;
        return s | INF;
    }
    if (eb == 255) return s;
    if (eb == 0) {
        if (ea == 0) return QNAN;
        return s | INF;
    }
    if (ea == 0) return s;
    ma |= 0x800000UL;
    mb |= 0x800000UL;
    e = ea - eb + 127;
    num = ma;
    if (num < mb) {
        num <<= 1;
        e--;
    }
    q = 0;
    for (i = 23; i >= 0; i--) {
        if (num >= mb) {
            num -= mb;
            q |= 1UL << i;
        }
        num <<= 1;
    }
    if (num > mb || (num == mb && (q & 1))) q++;
    if (q & 0x1000000UL) {
        q >>= 1;
        e++;
    }
    return pack(s, e, q);
}

uint32_t __utof(uint32_t v) {
    int16_t e = 31;
    uint32_t m, rem;
    if (v == 0) return 0;
    while (!(v & 0x80000000UL)) {
        v <<= 1;
        e--;
    }
    m = v >> 8;
    rem = v & 0xFF;
    if (rem > 0x80 || (rem == 0x80 && (m & 1))) m++;
    if (m & 0x1000000UL) {
        m >>= 1;
        e++;
    }
    return pack(0, e + 127, m);
}

uint32_t __itof(int32_t v) {
    if (v < 0) return __utof((uint32_t)(-v)) | SIGNBIT;
    return __utof((uint32_t)v);
}

int32_t __ftoi(uint32_t f) {
    int16_t e = (int16_t)((f >> 23) & 0xFF) - 127;
    uint32_t m;
    if (e < 0) return 0;
    if (e >= 31) return (f & SIGNBIT) ? (-2147483647L - 1) : 2147483647L;
    m = (f & 0x7FFFFFUL) | 0x800000UL;
    while (e > 23) { m <<= 1; e--; }
    while (e < 23) { m >>= 1; e++; }
    if (f & SIGNBIT) return -(int32_t)m;
    return (int32_t)m;
}

uint32_t __ftou(uint32_t f) {
    int16_t e = (int16_t)((f >> 23) & 0xFF) - 127;
    uint32_t m;
    if ((f & SIGNBIT) || e < 0) return 0;
    if (e >= 32) return 0xFFFFFFFFUL;
    m = (f & 0x7FFFFFUL) | 0x800000UL;
    while (e > 23) { m <<= 1; e--; }
    while (e < 23) { m >>= 1; e++; }
    return m;
}

/* -1, 0 o 1; 2 si alguno es NaN */
int __fcmp(uint32_t a, uint32_t b) {
    if ((a & 0x7FFFFFFFUL) > INF || (b & 0x7FFFFFFFUL) > INF) return 2;
    if (((a | b) & 0x7FFFFFFFUL) == 0) return 0;
    if ((a & SIGNBIT) != (b & SIGNBIT)) return (a & SIGNBIT) ? -1 : 1;
    if (a == b) return 0;
    if (a & SIGNBIT) return a > b ? -1 : 1;
    return a > b ? 1 : -1;
}

uint8_t __feq(uint32_t a, uint32_t b) { return __fcmp(a, b) == 0; }
uint8_t __fne(uint32_t a, uint32_t b) { return __fcmp(a, b) != 0; }
uint8_t __flt(uint32_t a, uint32_t b) { return __fcmp(a, b) == -1; }
uint8_t __fle(uint32_t a, uint32_t b) { int r = __fcmp(a, b); return r == -1 || r == 0; }
