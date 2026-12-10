/* Biblioteca de C de PyxPic: vsnprintf, vsprintf, vprintf, snprintf, getchar y assert. Va aparte de stdio.c para que un programa que solo usa printf o sprintf
   con un formato literal no cargue el formateador de ejecucion (que es mayor y necesita los argumentos variables). Usa las piezas de stdio.c. */
#include <stdint.h>
#include <stddef.h>
#include <stdio.h>
#include <stdarg.h>

#define F_SIGNED 1
#define F_UPPER 2
#define F_ZERO 4
#define F_LEFT 8
#define F_HEX 16

/* ---- printf con un formato que se conoce al ejecutar (vsnprintf y companeras) ----------------------------------------------------------------
   Admite %d %i %u %x %X %c %s %%, el modificador `l`, el ancho y los indicadores `-` y `0`, como las piezas de arriba. Los argumentos viajan
   por `...` (stdarg.h): un float no puede viajar, asi que `%f` se queda para printf y sprintf con un formato literal. `%s` lee una cadena de RAM. */
static void __vformat(const char *fmt, va_list ap) {
    uint8_t i = 0;
    char c;
    while ((c = fmt[i]) != 0) {
        uint8_t flags = 0;
        uint8_t width = 0;
        uint8_t is_long = 0;
        i++;
        if (c != '%') { __out(c); continue; }
        c = fmt[i];
        while (c == '-' || c == '0') {
            flags |= (c == '-') ? F_LEFT : F_ZERO;
            i++;
            c = fmt[i];
        }
        while (c >= '0' && c <= '9') {
            width = width * 10 + (c - '0');
            i++;
            c = fmt[i];
        }
        if (c == 'l') { is_long = 1; i++; c = fmt[i]; }
        if (c == 0) break;
        i++;
        if (c == 'd' || c == 'i') {
            long v = is_long ? va_arg(ap, long) : (long)va_arg(ap, int);
            __pr_num((unsigned long)v, flags | F_SIGNED, width);
        } else if (c == 'u' || c == 'x' || c == 'X') {
            unsigned long v = is_long ? va_arg(ap, unsigned long) : (unsigned long)va_arg(ap, unsigned int);
            if (c != 'u') flags |= F_HEX;
            if (c == 'X') flags |= F_UPPER;
            __pr_num(v, flags, width);
        } else if (c == 'c') {
            __out((char)va_arg(ap, int));
        } else if (c == 's') {
            char *s = va_arg(ap, char *);
            uint8_t n = 0;
            uint8_t pad = 0;
            while (s[n]) n++;
            if (width > n) pad = width - n;
            if (!(flags & F_LEFT)) { while (pad) { __out(' '); pad--; } }
            __pr_str_m(s);
            while (pad) { __out(' '); pad--; }
        } else if (c == '%') {
            __out('%');
        } else {
            __out('%');
            __out(c);
        }
    }
}

int vsnprintf(char *buf, size_t n, const char *fmt, va_list ap) {
    static char scratch[1];
    if (n == 0) { buf = scratch; n = 1; }
    __obegin_n(buf, n);
    __vformat(fmt, ap);
    return (int)__oend();
}

int vsprintf(char *buf, const char *fmt, va_list ap) {
    __obegin(buf);
    __vformat(fmt, ap);
    return (int)__oend();
}

int vprintf(const char *fmt, va_list ap) {
    __obegin(0);
    __vformat(fmt, ap);
    return (int)__oend();
}

int snprintf(char *buf, size_t n, const char *fmt, ...) {
    va_list ap;
    int r;
    va_start(ap, fmt);
    r = vsnprintf(buf, n, fmt, ap);
    va_end(ap);
    return r;
}

/* getchar lee con getch, que escribe el programa (como putch para la salida) */
int getchar(void) { return getch(); }

/* assert(): "Assertion failed: archivo:linea: condicion" por putch y el programa se detiene. El mensaje fijo se escribe caracter a caracter: un
   literal de cadena en la biblioteca ocuparia la tabla de textos que solo un archivo del programa puede usar. */
void __assert_fail(const char *expr, const char *file, int line) {
    __obegin(0);
    __out('A');
    __out('s');
    __out('s');
    __out('e');
    __out('r');
    __out('t');
    __out('i');
    __out('o');
    __out('n');
    __out(' ');
    __out('f');
    __out('a');
    __out('i');
    __out('l');
    __out('e');
    __out('d');
    __out(':');
    __out(' ');
    __pr_str_r(file);
    __out(':');
    __pr_num((unsigned long)line, 0, 0);
    __out(':');
    __out(' ');
    __pr_str_r(expr);
    __out('\n');
    __oend();
    for (;;) { }
}
