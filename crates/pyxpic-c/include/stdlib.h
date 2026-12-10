/* <stdlib.h> de PyxPic: lo que cabe en un PIC16 sin pila de datos ni memoria dinamica (no hay malloc). */
#ifndef _STDLIB_H_
#define _STDLIB_H_
#include <stddef.h>

#define RAND_MAX 32767
#define EXIT_SUCCESS 0
#define EXIT_FAILURE 1

int abs(int v);
void abort(void);
void exit(int status);
void qsort(void *base, size_t n, size_t size, int (*cmp)(const void *, const void *));
void *bsearch(const void *key, const void *base, size_t n, size_t size, int (*cmp)(const void *, const void *));
long labs(long v);
int rand(void);
void srand(unsigned int seed);

int __atoi_m(char *s);
int __atoi_r(const char *s);
long __atol_m(char *s);
long __atol_r(const char *s);

/* como en XC8: escriben el numero en `buf` y devuelven `buf` */
char *itoa(char *buf, int value, int base);
char *utoa(char *buf, unsigned int value, int base);
char *ltoa(char *buf, long value, int base);
char *ultoa(char *buf, unsigned long value, int base);

#endif
