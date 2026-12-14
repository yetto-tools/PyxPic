/* Biblioteca de C de PyxPic: <stdlib.h>. */
#include <stdint.h>
#include <stddef.h>
#include <stdlib.h>
#include <errno.h>

int abs(int v) { return v < 0 ? -v : v; }
long labs(long v) { return v < 0 ? -v : v; }

static uint16_t rand_state = 1;
int rand(void) { rand_state = rand_state * 25173U + 13849U; return (int)(rand_state & 0x7FFF); }
void srand(unsigned int seed) { rand_state = seed; }

long __atol_m(char *s) {
    long v = 0;
    uint8_t neg = 0;
    while (*s == ' ') s++;
    if (*s == '-') { neg = 1; s++; } else if (*s == '+') { s++; }
    while (*s >= '0' && *s <= '9') { v = v * 10 + (*s - '0'); s++; }
    return neg ? -v : v;
}
long __atol_r(const char *s) {
    long v = 0;
    uint8_t neg = 0;
    uint8_t i = 0;
    while (s[i] == ' ') i++;
    if (s[i] == '-') { neg = 1; i++; } else if (s[i] == '+') { i++; }
    while (s[i] >= '0' && s[i] <= '9') { v = v * 10 + (s[i] - '0'); i++; }
    return neg ? -v : v;
}
int __atoi_m(char *s) { return (int)__atol_m(s); }
int __atoi_r(const char *s) { return (int)__atol_r(s); }

/* escribe `v` en `buf` en la base dada (2 a 16); devuelve `buf` */
static char *digits(char *buf, unsigned long v, int base, uint8_t neg) {
    char tmp[34];
    uint8_t n = 0;
    uint8_t i = 0;
    if (base < 2 || base > 16) base = 10;
    do {
        uint8_t d = (uint8_t)(v % (unsigned long)base);
        v = v / (unsigned long)base;
        tmp[n] = d < 10 ? '0' + d : 'a' + d - 10;
        n++;
    } while (v);
    if (neg) { buf[i] = '-'; i++; }
    while (n) { n--; buf[i] = tmp[n]; i++; }
    buf[i] = 0;
    return buf;
}

char *ultoa(char *buf, unsigned long value, int base) { return digits(buf, value, base, 0); }
char *utoa(char *buf, unsigned int value, int base) { return digits(buf, (unsigned long)value, base, 0); }
char *ltoa(char *buf, long value, int base) {
    if (value < 0 && base == 10) return digits(buf, (unsigned long)(-value), base, 1);
    return digits(buf, (unsigned long)value, base, 0);
}
char *itoa(char *buf, int value, int base) { return ltoa(buf, (long)value, base); }

/* errno: la variable global de <errno.h>; la biblioteca de PyxPic no la modifica (no hay funciones que fallen con EDOM o ERANGE) */
int errno;

/* El programa termina: no hay sistema al que volver, asi que se queda en un bucle (como el exit de XC8 en un PIC sin sistema) */
void abort(void) { for (;;) { } }
void exit(int status) { (void)status; for (;;) { } }

/* qsort: ordenacion por insercion (estable, sin recursion y con RAM fija); los elementos se intercambian byte a byte.
   El comparador recibe punteros a RAM: con `const void *` y un tipo de mas de un byte (`const int *`) funciona; un `const uint8_t *` apunta a la
   memoria de programa en PyxPic y no sirve para leer los elementos. */
void qsort(void *base, size_t n, size_t size, int (*cmp)(const void *, const void *)) {
    uint8_t *b = (uint8_t *)base;
    size_t i;
    size_t j;
    size_t k;
    uint8_t t;
    uint8_t *p;
    uint8_t *q;
    for (i = 1; i < n; i++) {
        j = i;
        while (j > 0) {
            p = b + (j - 1) * size;
            q = b + j * size;
            if (cmp(p, q) <= 0) break;
            for (k = 0; k < size; k++) { t = p[k]; p[k] = q[k]; q[k] = t; }
            j--;
        }
    }
}

/* bsearch: busqueda binaria en un arreglo ordenado; devuelve el elemento o 0 */
void *bsearch(const void *key, const void *base, size_t n, size_t size, int (*cmp)(const void *, const void *)) {
    uint8_t *b = (uint8_t *)base;
    size_t lo = 0;
    size_t hi = n;
    size_t mid;
    int c;
    while (lo < hi) {
        mid = lo + (hi - lo) / 2;
        c = cmp(key, b + mid * size);
        if (c == 0) return b + mid * size;
        if (c < 0) hi = mid; else lo = mid + 1;
    }
    return 0;
}

/* ---- strtol y strtoul (con endptr para cadenas de RAM) ----------------------------------------------------------------------------------------
/* El numero de `S`: devuelve su valor absoluto, cuantos caracteres uso (0 si no habia numero) y si era negativo o se desbordo. `base` 0 elige 8, 10 o 16
   por el prefijo. S[i] sirve igual para una cadena de RAM y para una de la memoria de programa. */
unsigned long __strparse_m(char * s, int base, uint8_t *used, uint8_t *neg, uint8_t *ovf) {
    unsigned long v = 0;
    unsigned long limit;
    uint8_t i = 0;
    uint8_t start;
    uint8_t d;
    char c;
    *neg = 0;
    *ovf = 0;
    *used = 0;
    while (s[i] == ' ' || (s[i] >= 9 && s[i] <= 13)) i++;
    if (s[i] == '-') { *neg = 1; i++; } else if (s[i] == '+') { i++; }
    if ((base == 0 || base == 16) && s[i] == '0' && (s[i + 1] == 'x' || s[i + 1] == 'X')) { i += 2; base = 16; }
    else if (base == 0) { base = (s[i] == '0') ? 8 : 10; }
    if (base < 2 || base > 36) return 0;
    start = i;
    limit = 0xFFFFFFFFUL / (unsigned long)base;
    for (;;) {
        c = s[i];
        if (c >= '0' && c <= '9') d = c - '0';
        else if (c >= 'a' && c <= 'z') d = c - 'a' + 10;
        else if (c >= 'A' && c <= 'Z') d = c - 'A' + 10;
        else break;
        if (d >= base) break;
        if (v > limit || (v == limit && d > 0xFFFFFFFFUL - limit * (unsigned long)base)) *ovf = 1;
        else v = v * (unsigned long)base + d;
        i++;
    }
    if (i == start) return 0;
    *used = i;
    return v;
}

unsigned long __strtoul_m(char * s, char **end, int base) {
    uint8_t used;
    uint8_t neg;
    uint8_t ovf;
    unsigned long v = __strparse_m(s, base, &used, &neg, &ovf);
    if (end) *end = s + used;
    if (ovf) { errno = ERANGE; return 0xFFFFFFFFUL; }
    return neg ? -v : v;
}

long __strtol_m(char * s, char **end, int base) {
    uint8_t used;
    uint8_t neg;
    uint8_t ovf;
    unsigned long v = __strparse_m(s, base, &used, &neg, &ovf);
    if (end) *end = s + used;
    if (ovf || (neg && v > 0x80000000UL) || (!neg && v > 0x7FFFFFFFUL)) {
        errno = ERANGE;
        return neg ? (-0x7FFFFFFFL - 1) : 0x7FFFFFFFL;
    }
    return neg ? -(long)v : (long)v;
}

/* El numero de `S`: devuelve su valor absoluto, cuantos caracteres uso (0 si no habia numero) y si era negativo o se desbordo. `base` 0 elige 8, 10 o 16
   por el prefijo. S[i] sirve igual para una cadena de RAM y para una de la memoria de programa. */
unsigned long __strparse_r(const char * s, int base, uint8_t *used, uint8_t *neg, uint8_t *ovf) {
    unsigned long v = 0;
    unsigned long limit;
    uint8_t i = 0;
    uint8_t start;
    uint8_t d;
    char c;
    *neg = 0;
    *ovf = 0;
    *used = 0;
    while (s[i] == ' ' || (s[i] >= 9 && s[i] <= 13)) i++;
    if (s[i] == '-') { *neg = 1; i++; } else if (s[i] == '+') { i++; }
    if ((base == 0 || base == 16) && s[i] == '0' && (s[i + 1] == 'x' || s[i + 1] == 'X')) { i += 2; base = 16; }
    else if (base == 0) { base = (s[i] == '0') ? 8 : 10; }
    if (base < 2 || base > 36) return 0;
    start = i;
    limit = 0xFFFFFFFFUL / (unsigned long)base;
    for (;;) {
        c = s[i];
        if (c >= '0' && c <= '9') d = c - '0';
        else if (c >= 'a' && c <= 'z') d = c - 'a' + 10;
        else if (c >= 'A' && c <= 'Z') d = c - 'A' + 10;
        else break;
        if (d >= base) break;
        if (v > limit || (v == limit && d > 0xFFFFFFFFUL - limit * (unsigned long)base)) *ovf = 1;
        else v = v * (unsigned long)base + d;
        i++;
    }
    if (i == start) return 0;
    *used = i;
    return v;
}

unsigned long __strtoul_r(const char * s, char **end, int base) {
    uint8_t used;
    uint8_t neg;
    uint8_t ovf;
    unsigned long v = __strparse_r(s, base, &used, &neg, &ovf);
    if (end) *end = 0; /* un puntero de RAM no apunta a la memoria de programa: con un literal no hay endptr */
    if (ovf) { errno = ERANGE; return 0xFFFFFFFFUL; }
    return neg ? -v : v;
}

long __strtol_r(const char * s, char **end, int base) {
    uint8_t used;
    uint8_t neg;
    uint8_t ovf;
    unsigned long v = __strparse_r(s, base, &used, &neg, &ovf);
    if (end) *end = 0; /* un puntero de RAM no apunta a la memoria de programa: con un literal no hay endptr */
    if (ovf || (neg && v > 0x80000000UL) || (!neg && v > 0x7FFFFFFFUL)) {
        errno = ERANGE;
        return neg ? (-0x7FFFFFFFL - 1) : 0x7FFFFFFFL;
    }
    return neg ? -(long)v : (long)v;
}

/* ---- strtod y atof (float de 32 bits; endptr solo para cadenas de RAM) ---- */
float __strtod_m(char *s, char **end) {
    uint32_t mant = 0;
    int16_t exp10 = 0;
    int16_t e;
    uint8_t i = 0;
    uint8_t digits = 0;
    uint8_t any = 0;
    uint8_t neg = 0;
    uint8_t dot = 0;
    char c;
    float v;
    while (s[i] == ' ' || (s[i] >= 9 && s[i] <= 13)) i++;
    if (s[i] == '-') { neg = 1; i++; } else if (s[i] == '+') { i++; }
    for (;;) {
        c = s[i];
        if (c >= '0' && c <= '9') {
            any = 1;
            if (digits < 9) {
                mant = mant * 10 + (c - '0');
                if (mant) digits++;
                if (dot) exp10--;
            } else if (!dot) {
                exp10++;
            }
            i++;
        } else if (c == '.' && !dot) {
            dot = 1;
            i++;
        } else {
            break;
        }
    }
    if (!any) { if (end) *end = s; return 0.0f; }
    if (s[i] == 'e' || s[i] == 'E') {
        uint8_t j = i + 1;
        uint8_t eneg = 0;
        int16_t ev = 0;
        uint8_t has = 0;
        if (s[j] == '-') { eneg = 1; j++; } else if (s[j] == '+') { j++; }
        while (s[j] >= '0' && s[j] <= '9') { has = 1; if (ev < 1000) ev = ev * 10 + (s[j] - '0'); j++; }
        if (has) { exp10 += eneg ? -ev : ev; i = j; }
    }
    if (end) *end = s + i;
    if (mant == 0) return 0.0f;
    v = (float)mant;
    e = exp10;
    /* como la de XC8: una multiplicacion o division por 10 por cada potencia (un redondeo por paso; 123.456 queda un bit por debajo del exacto) */
    while (e > 0) { v = v * 10.0f; e--; }
    while (e < 0) { v = v / 10.0f; e++; }
    return neg ? -v : v;
}
float __atof_m(char *s) { return __strtod_m(s, 0); }

float __strtod_r(const char *s, char **end) {
    uint32_t mant = 0;
    int16_t exp10 = 0;
    int16_t e;
    uint8_t i = 0;
    uint8_t digits = 0;
    uint8_t any = 0;
    uint8_t neg = 0;
    uint8_t dot = 0;
    char c;
    float v;
    while (s[i] == ' ' || (s[i] >= 9 && s[i] <= 13)) i++;
    if (s[i] == '-') { neg = 1; i++; } else if (s[i] == '+') { i++; }
    for (;;) {
        c = s[i];
        if (c >= '0' && c <= '9') {
            any = 1;
            if (digits < 9) {
                mant = mant * 10 + (c - '0');
                if (mant) digits++;
                if (dot) exp10--;
            } else if (!dot) {
                exp10++;
            }
            i++;
        } else if (c == '.' && !dot) {
            dot = 1;
            i++;
        } else {
            break;
        }
    }
    if (!any) { if (end) *end = 0; return 0.0f; }
    if (s[i] == 'e' || s[i] == 'E') {
        uint8_t j = i + 1;
        uint8_t eneg = 0;
        int16_t ev = 0;
        uint8_t has = 0;
        if (s[j] == '-') { eneg = 1; j++; } else if (s[j] == '+') { j++; }
        while (s[j] >= '0' && s[j] <= '9') { has = 1; if (ev < 1000) ev = ev * 10 + (s[j] - '0'); j++; }
        if (has) { exp10 += eneg ? -ev : ev; i = j; }
    }
    if (end) *end = 0; /* un puntero de RAM no apunta a la memoria de programa: con un literal no hay endptr */
    if (mant == 0) return 0.0f;
    v = (float)mant;
    e = exp10;
    /* como la de XC8: una multiplicacion o division por 10 por cada potencia (un redondeo por paso; 123.456 queda un bit por debajo del exacto) */
    while (e > 0) { v = v * 10.0f; e--; }
    while (e < 0) { v = v / 10.0f; e++; }
    return neg ? -v : v;
}
float __atof_r(const char *s) { return __strtod_r(s, 0); }

/* div, ldiv, udiv y uldiv: el cociente y el resto de una vez (devuelven un struct por valor) */
div_t div(int n, int d) { div_t r; r.quot = n / d; r.rem = n % d; return r; }
ldiv_t ldiv(long n, long d) { ldiv_t r; r.quot = n / d; r.rem = n % d; return r; }
udiv_t udiv(unsigned int n, unsigned int d) { udiv_t r; r.quot = n / d; r.rem = n % d; return r; }
uldiv_t uldiv(unsigned long n, unsigned long d) { uldiv_t r; r.quot = n / d; r.rem = n % d; return r; }
