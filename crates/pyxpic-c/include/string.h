/* <string.h> de PyxPic. strlen, strcmp, strcpy... aceptan una cadena en RAM (char *) o en la memoria de programa (const char *, un literal):
   el compilador elige la variante `__nombre_m` (RAM) o `__nombre_r` (memoria de programa) segun el argumento. */
#ifndef _STRING_H_
#define _STRING_H_
#include <stddef.h>

size_t __strlen_m(char *s);
size_t __strlen_r(const char *s);
char *__strcpy_m(char *d, char *s);
char *__strcpy_r(char *d, const char *s);
char *__strncpy_m(char *d, char *s, size_t n);
char *__strncpy_r(char *d, const char *s, size_t n);
char *__strcat_m(char *d, char *s);
char *__strcat_r(char *d, const char *s);
int __strcmp_mm(char *a, char *b);
int __strcmp_mr(char *a, const char *b);
int __strcmp_rm(const char *a, char *b);
int __strcmp_rr(const char *a, const char *b);
int __strncmp_mm(char *a, char *b, size_t n);
int __strncmp_mr(char *a, const char *b, size_t n);
int __strncmp_rm(const char *a, char *b, size_t n);
int __strncmp_rr(const char *a, const char *b, size_t n);
char *__strchr_m(char *s, int c);
char *strrchr(char *s, int c);
char *strstr(char *h, char *n);

void *memcpy(void *d, void *s, size_t n);
void *memmove(void *d, void *s, size_t n);
void *memset(void *d, int c, size_t n);
int memcmp(void *a, void *b, size_t n);
void *memchr(void *p, int c, size_t n);
void *__memcpy_r(void *d, const char *s, size_t n);
int __memcmp_mr(void *a, const char *b, size_t n);

#endif
