/* <stdio.h> de PyxPic. printf, sprintf, puts y putchar se expanden al compilar (el formato tiene que ser una cadena literal): no hay `...`.
   Como en XC8, la salida de printf, puts y putchar va a `putch`, que escribe el programa (por ejemplo, a la UART):
       void putch(char c) { while (!TXIF) {} TXREG = c; }
   Admite %d %i %u %x %X %c %s %f %%, el modificador `l` (long), el ancho y el relleno con ceros (%02X, %5d, %-5d). */
#ifndef _STDIO_H_
#define _STDIO_H_
#include <stddef.h>

void putch(char c);

/* piezas de la biblioteca que usa el compilador */
void __obegin(char *buf);
unsigned int __oend(void);
void __out(char c);
void __pr_num(unsigned long v, unsigned char flags, unsigned char width);
void __pr_float(float v, unsigned char decimals);
void __pr_str_m(char *s);
void __pr_str_r(const char *s);
void __puts_m(char *s);
void __puts_r(const char *s);

#endif
