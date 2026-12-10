/* Biblioteca de C de PyxPic: <stdlib.h>. */
#include <stdint.h>
#include <stddef.h>
#include <stdlib.h>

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
