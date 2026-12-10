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

/* ---- strspn, strcspn, strpbrk, strncat, strlcpy, strlcat, strnlen, stpcpy y strtok ----------------------------------------------------------------
   Como strcpy y strcat: el primer argumento es una cadena de RAM y el segundo (el conjunto de caracteres o el origen) puede estar en RAM (`_m`) o en
   la memoria de programa (`_r`, un literal); el compilador elige la variante. */
static uint8_t __in_m(char c, char *set) { while (*set) { if (*set == c) return 1; set++; } return 0; }
static uint8_t __in_r(char c, const char *set) { uint8_t i = 0; while (set[i]) { if (set[i] == c) return 1; i++; } return 0; }

size_t __strspn_m(char *s, char *set) { size_t n = 0; while (s[n] && __in_m(s[n], set)) n++; return n; }
size_t __strspn_r(char *s, const char *set) { size_t n = 0; while (s[n] && __in_r(s[n], set)) n++; return n; }
size_t __strcspn_m(char *s, char *set) { size_t n = 0; while (s[n] && !__in_m(s[n], set)) n++; return n; }
size_t __strcspn_r(char *s, const char *set) { size_t n = 0; while (s[n] && !__in_r(s[n], set)) n++; return n; }
char *__strpbrk_m(char *s, char *set) { while (*s) { if (__in_m(*s, set)) return s; s++; } return 0; }
char *__strpbrk_r(char *s, const char *set) { while (*s) { if (__in_r(*s, set)) return s; s++; } return 0; }

/* stpcpy: como strcpy, pero devuelve el final de la copia (el caracter 0) */
char *__stpcpy_m(char *d, char *s) { while (*s) { *d = *s; d++; s++; } *d = 0; return d; }
char *__stpcpy_r(char *d, const char *s) { uint8_t i = 0; while (s[i]) { *d = s[i]; d++; i++; } *d = 0; return d; }

char *__strncat_m(char *d, char *s, size_t n) {
    char *e = d;
    size_t i = 0;
    while (*e) e++;
    while (i < n && s[i]) { e[i] = s[i]; i++; }
    e[i] = 0;
    return d;
}
char *__strncat_r(char *d, const char *s, size_t n) {
    char *e = d;
    size_t i = 0;
    while (*e) e++;
    while (i < n && s[i]) { e[i] = s[i]; i++; }
    e[i] = 0;
    return d;
}

/* strlcpy y strlcat: copian como mucho n - 1 caracteres, terminan en 0 y devuelven el largo que habria tenido el resultado */
size_t __strlcpy_m(char *d, char *s, size_t n) {
    size_t len = 0;
    size_t c;
    size_t i = 0;
    while (s[len]) len++;
    if (n) {
        c = len < n - 1 ? len : n - 1;
        while (i < c) { d[i] = s[i]; i++; }
        d[c] = 0;
    }
    return len;
}
size_t __strlcpy_r(char *d, const char *s, size_t n) {
    size_t len = 0;
    size_t c;
    size_t i = 0;
    while (s[len]) len++;
    if (n) {
        c = len < n - 1 ? len : n - 1;
        while (i < c) { d[i] = s[i]; i++; }
        d[c] = 0;
    }
    return len;
}
size_t __strlcat_m(char *d, char *s, size_t n) {
    size_t dl = 0;
    size_t sl = 0;
    size_t c;
    size_t i = 0;
    while (dl < n && d[dl]) dl++;
    while (s[sl]) sl++;
    if (dl == n) return n + sl;
    c = sl < n - dl - 1 ? sl : n - dl - 1;
    while (i < c) { d[dl + i] = s[i]; i++; }
    d[dl + c] = 0;
    return dl + sl;
}
size_t __strlcat_r(char *d, const char *s, size_t n) {
    size_t dl = 0;
    size_t sl = 0;
    size_t c;
    size_t i = 0;
    while (dl < n && d[dl]) dl++;
    while (s[sl]) sl++;
    if (dl == n) return n + sl;
    c = sl < n - dl - 1 ? sl : n - dl - 1;
    while (i < c) { d[dl + i] = s[i]; i++; }
    d[dl + c] = 0;
    return dl + sl;
}

size_t __strnlen_m(char *s, size_t n) { size_t i = 0; while (i < n && s[i]) i++; return i; }
size_t __strnlen_r(const char *s, size_t n) { size_t i = 0; while (i < n && s[i]) i++; return i; }

/* strtok: parte la cadena de RAM en campos separados por cualquiera de los caracteres de `d`; guarda donde seguir (no es reentrante) */
static char *__tok;
char *__strtok_m(char *s, char *d) {
    char *start;
    if (s == 0) s = __tok;
    if (s == 0) return 0;
    while (*s && __in_m(*s, d)) s++;
    if (*s == 0) { __tok = 0; return 0; }
    start = s;
    while (*s && !__in_m(*s, d)) s++;
    if (*s) { *s = 0; __tok = s + 1; } else { __tok = 0; }
    return start;
}
char *__strtok_r(char *s, const char *d) {
    char *start;
    if (s == 0) s = __tok;
    if (s == 0) return 0;
    while (*s && __in_r(*s, d)) s++;
    if (*s == 0) { __tok = 0; return 0; }
    start = s;
    while (*s && !__in_r(*s, d)) s++;
    if (*s) { *s = 0; __tok = s + 1; } else { __tok = 0; }
    return start;
}

/* solo para bloques y cadenas de RAM, como strchr */
void *memrchr(void *p, int c, size_t n) {
    uint8_t *b = (uint8_t *)p;
    while (n) {
        n--;
        if (b[n] == (uint8_t)c) return b + n;
    }
    return 0;
}
char *strchrnul(char *s, int c) { while (*s && *s != (char)c) s++; return s; }
void *mempcpy(void *d, void *s, size_t n) { memcpy(d, s, n); return (uint8_t *)d + n; }
