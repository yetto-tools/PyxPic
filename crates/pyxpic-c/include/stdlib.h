/* <stdlib.h> de PyxPic: lo que cabe en un PIC16 sin pila de datos ni memoria dinamica (no hay malloc). */
#ifndef _STDLIB_H_
#define _STDLIB_H_
#include <stddef.h>
#include <stdint.h>

#define RAND_MAX 32767
#define EXIT_SUCCESS 0
#define EXIT_FAILURE 1

int abs(int v);
typedef struct { int quot, rem; } div_t;
typedef struct { long quot, rem; } ldiv_t;
typedef struct { unsigned int quot, rem; } udiv_t;
typedef struct { unsigned long quot, rem; } uldiv_t;
div_t div(int n, int d);
ldiv_t ldiv(long n, long d);
udiv_t udiv(unsigned int n, unsigned int d);
uldiv_t uldiv(unsigned long n, unsigned long d);
void abort(void);
unsigned long __strparse_m(char *s, int base, uint8_t *used, uint8_t *neg, uint8_t *ovf);
unsigned long __strparse_r(const char *s, int base, uint8_t *used, uint8_t *neg, uint8_t *ovf);
unsigned long __strtoul_m(char *s, char **end, int base);
unsigned long __strtoul_r(const char *s, char **end, int base);
long __strtol_m(char *s, char **end, int base);
long __strtol_r(const char *s, char **end, int base);
float __strtod_m(char *s, char **end);
float __strtod_r(const char *s, char **end);
float __atof_m(char *s);
float __atof_r(const char *s);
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
