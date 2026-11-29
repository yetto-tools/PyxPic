/* <stddef.h> de PyxPic. */
#ifndef _STDDEF_H_
#define _STDDEF_H_

typedef unsigned int size_t;
typedef int ptrdiff_t;
typedef unsigned int wchar_t;

#define NULL ((void *)0)
#define offsetof(type, member) __builtin_offsetof(type, member)

#endif
