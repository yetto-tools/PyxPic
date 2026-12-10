/* <stdarg.h> de PyxPic. Una funcion con `...` recibe los argumentos de mas en un area de RAM propia que llena quien llama (cada uno con las
   promociones de C: `char` y `short` como `int`); `va_arg(ap, tipo)` es una forma del lenguaje que lee el valor siguiente de esa area.
   Admite enteros (hasta 32 bits) y punteros a RAM; un float o un texto de la memoria de programa no viajan por los argumentos variables.
   `va_list` es un puntero a bytes, y la funcion variadica tiene que definirse en el mismo archivo desde el que se llama. */
#ifndef _STDARG_H_
#define _STDARG_H_
#include <stdint.h>

typedef uint8_t *va_list;

#define va_start(ap, last) ((ap) = (va_list)__va_start())
#define va_end(ap) ((void)0)
#define va_copy(dst, src) ((dst) = (src))

#endif
