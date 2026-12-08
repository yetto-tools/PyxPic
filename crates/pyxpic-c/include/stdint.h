/* <stdint.h> de PyxPic para PIC16: int de 16 bits, long de 32, char sin signo por omision. */
#ifndef _STDINT_H_
#define _STDINT_H_

typedef signed char int8_t;
typedef unsigned char uint8_t;
typedef int int16_t;
typedef unsigned int uint16_t;
typedef __int24 int24_t;
typedef __uint24 uint24_t;
typedef long int32_t;
typedef unsigned long uint32_t;

typedef int8_t int_least8_t;
typedef uint8_t uint_least8_t;
typedef int16_t int_least16_t;
typedef uint16_t uint_least16_t;
typedef int24_t int_least24_t;
typedef uint24_t uint_least24_t;
typedef int32_t int_least32_t;
typedef uint32_t uint_least32_t;

typedef int8_t int_fast8_t;
typedef uint8_t uint_fast8_t;
typedef int16_t int_fast16_t;
typedef uint16_t uint_fast16_t;
typedef int24_t int_fast24_t;
typedef uint24_t uint_fast24_t;
typedef int32_t int_fast32_t;
typedef uint32_t uint_fast32_t;

typedef int16_t intptr_t;
typedef uint16_t uintptr_t;
typedef int32_t intmax_t;
typedef uint32_t uintmax_t;

#define INT8_MIN (-128)
#define INT8_MAX 127
#define UINT8_MAX 255
#define INT16_MIN (-32767 - 1)
#define INT16_MAX 32767
#define UINT16_MAX 65535U
#define INT24_MIN (-8388608L)
#define INT24_MAX (8388607L)
#define UINT24_MAX (16777215UL)
#define INT_LEAST24_MIN INT24_MIN
#define INT_LEAST24_MAX INT24_MAX
#define UINT_LEAST24_MAX UINT24_MAX
#define INT_FAST24_MIN INT24_MIN
#define INT_FAST24_MAX INT24_MAX
#define UINT_FAST24_MAX UINT24_MAX
#define INT32_MIN (-2147483647L - 1)
#define INT32_MAX 2147483647L
#define UINT32_MAX 4294967295UL

#define INT8_C(v) (v)
#define UINT8_C(v) (v)
#define INT16_C(v) (v)
#define UINT16_C(v) (v ## U)
#define INT32_C(v) (v ## L)
#define UINT32_C(v) (v ## UL)

#endif
