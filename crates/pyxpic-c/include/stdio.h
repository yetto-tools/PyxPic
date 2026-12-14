/* <stdio.h> de PyxPic. printf, sprintf, puts y putchar se expanden al compilar (el formato tiene que ser una cadena literal): no hay `...`.
   Como en XC8, la salida de printf, puts y putchar va a `putch`, que escribe el programa (por ejemplo, a la UART):
       void putch(char c) { while (!TXIF) {} TXREG = c; }
   Admite %d %i %u %x %X %c %s %f %%, el modificador `l` (long), el ancho y el relleno con ceros (%02X, %5d, %-5d). */
#ifndef _STDIO_H_
#define _STDIO_H_
#include <stddef.h>
#include <stdarg.h>

void putch(char c);
/* getchar() y todo lo que lee usa getch(), que escribe el programa (como putch para la salida) */
int getch(void);
int getchar(void);

/* con un formato que se conoce al ejecutar (los argumentos viajan por `...`): %d %i %u %x %X %c %s %% con `l`, ancho y `-`/`0`; sin %f.
   `%s` recibe una cadena de RAM (un char *), no un literal. printf y sprintf con un formato literal no tienen esas dos limitaciones. */
int snprintf(char *buf, size_t n, const char *fmt, ...);
int vsnprintf(char *buf, size_t n, const char *fmt, va_list ap);
int vsprintf(char *buf, const char *fmt, va_list ap);
int vprintf(const char *fmt, va_list ap);

/* piezas de la biblioteca que usa el compilador */
void __obegin(char *buf);
void __obegin_n(char *buf, unsigned int n);
unsigned int __oend(void);
void __out(char c);
void __pr_num(unsigned long v, unsigned char flags, unsigned char width);
void __pr_float(float v, unsigned char decimals);
void __pr_float_e(float v, unsigned char decimals, unsigned char upper);
void __pr_float_g(float v, unsigned char precision, unsigned char upper);
void __pr_str_m(char *s);
void __pr_str_r(const char *s);
void __puts_m(char *s);
void __puts_r(const char *s);

#endif
