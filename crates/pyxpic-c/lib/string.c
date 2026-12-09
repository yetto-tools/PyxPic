/* Biblioteca de C de PyxPic: <string.h>. Se compila con el propio PyxPic y se enlaza sola cuando el programa la usa. */
#include <stdint.h>
#include <stddef.h>
#include <string.h>

size_t __strlen_m(char *s) { size_t n = 0; while (s[n]) n++; return n; }
size_t __strlen_r(const char *s) { size_t n = 0; while (s[n]) n++; return n; }

char *__strcpy_m(char *d, char *s) { uint8_t i = 0; while (s[i]) { d[i] = s[i]; i++; } d[i] = 0; return d; }
char *__strcpy_r(char *d, const char *s) { uint8_t i = 0; while (s[i]) { d[i] = s[i]; i++; } d[i] = 0; return d; }

char *__strncpy_m(char *d, char *s, size_t n) { size_t i = 0; while (i < n && s[i]) { d[i] = s[i]; i++; } while (i < n) { d[i] = 0; i++; } return d; }
char *__strncpy_r(char *d, const char *s, size_t n) { size_t i = 0; while (i < n && s[i]) { d[i] = s[i]; i++; } while (i < n) { d[i] = 0; i++; } return d; }

char *__strcat_m(char *d, char *s) { uint8_t e = 0; uint8_t i = 0; while (d[e]) e++; while (s[i]) { d[e + i] = s[i]; i++; } d[e + i] = 0; return d; }
char *__strcat_r(char *d, const char *s) { uint8_t e = 0; uint8_t i = 0; while (d[e]) e++; while (s[i]) { d[e + i] = s[i]; i++; } d[e + i] = 0; return d; }

int __strcmp_mm(char *a, char *b) { uint8_t i = 0; while (a[i] && a[i] == b[i]) i++; return (int)a[i] - (int)b[i]; }
int __strcmp_mr(char *a, const char *b) { uint8_t i = 0; while (a[i] && a[i] == b[i]) i++; return (int)a[i] - (int)b[i]; }
int __strcmp_rm(const char *a, char *b) { uint8_t i = 0; while (a[i] && a[i] == b[i]) i++; return (int)a[i] - (int)b[i]; }
int __strcmp_rr(const char *a, const char *b) { uint8_t i = 0; while (a[i] && a[i] == b[i]) i++; return (int)a[i] - (int)b[i]; }

int __strncmp_mm(char *a, char *b, size_t n) { size_t i = 0; while (i < n && a[i] && a[i] == b[i]) i++; if (i == n) return 0; return (int)a[i] - (int)b[i]; }
int __strncmp_mr(char *a, const char *b, size_t n) { size_t i = 0; while (i < n && a[i] && a[i] == b[i]) i++; if (i == n) return 0; return (int)a[i] - (int)b[i]; }
int __strncmp_rm(const char *a, char *b, size_t n) { size_t i = 0; while (i < n && a[i] && a[i] == b[i]) i++; if (i == n) return 0; return (int)a[i] - (int)b[i]; }
int __strncmp_rr(const char *a, const char *b, size_t n) { size_t i = 0; while (i < n && a[i] && a[i] == b[i]) i++; if (i == n) return 0; return (int)a[i] - (int)b[i]; }

char *__strchr_m(char *s, int c) {
    while (1) {
        if (*s == (char)c) return s;
        if (*s == 0) return 0;
        s++;
    }
}

void *memcpy(void *d, void *s, size_t n) {
    char *dd = (char *)d;
    char *ss = (char *)s;
    size_t i = 0;
    while (i < n) { dd[i] = ss[i]; i++; }
    return d;
}

void *memmove(void *d, void *s, size_t n) {
    char *dd = (char *)d;
    char *ss = (char *)s;
    size_t i;
    if (dd <= ss) {
        i = 0;
        while (i < n) { dd[i] = ss[i]; i++; }
    } else {
        i = n;
        while (i) { i--; dd[i] = ss[i]; }
    }
    return d;
}

void *memset(void *d, int c, size_t n) {
    char *dd = (char *)d;
    size_t i = 0;
    while (i < n) { dd[i] = (char)c; i++; }
    return d;
}

int memcmp(void *a, void *b, size_t n) {
    char *aa = (char *)a;
    char *bb = (char *)b;
    size_t i = 0;
    while (i < n) {
        if (aa[i] != bb[i]) return (int)aa[i] - (int)bb[i];
        i++;
    }
    return 0;
}

/* Variantes con el origen en la memoria de programa (un literal o una tabla const): el compilador las elige. */
void *__memcpy_r(void *d, const char *s, size_t n) {
    char *dd = (char *)d;
    size_t i = 0;
    while (i < n) { dd[i] = s[i]; i++; }
    return d;
}

int __memcmp_mr(void *a, const char *b, size_t n) {
    char *aa = (char *)a;
    size_t i = 0;
    while (i < n) {
        if (aa[i] != b[i]) return (int)aa[i] - (int)b[i];
        i++;
    }
    return 0;
}

/* Solo para cadenas y bloques en RAM, como `strchr`. */
char *strrchr(char *s, int c) {
    char *last = 0;
    while (1) {
        if (*s == (char)c) last = s;
        if (*s == 0) return last;
        s++;
    }
}

void *memchr(void *p, int c, size_t n) {
    uint8_t *b = (uint8_t *)p;
    size_t i = 0;
    while (i < n) {
        if (b[i] == (uint8_t)c) return b + i;
        i++;
    }
    return 0;
}

char *strstr(char *h, char *n) {
    if (*n == 0) return h;
    while (*h) {
        uint8_t i = 0;
        while (n[i] && h[i] == n[i]) i++;
        if (n[i] == 0) return h;
        h++;
    }
    return 0;
}
