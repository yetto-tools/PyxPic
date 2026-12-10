/* <assert.h> de PyxPic. Con NDEBUG definido no hace nada; si no, una condicion falsa escribe "Assertion failed: archivo:linea: condicion" por putch
   (como printf) y detiene el programa. */
#ifndef _ASSERT_H_
#define _ASSERT_H_

#undef assert
#ifdef NDEBUG
#define assert(x) ((void)0)
#else
#define assert(x) ((void)((x) || (__assert_fail(#x, __FILE__, __LINE__), 0)))
#endif

void __assert_fail(const char *expr, const char *file, int line);

#endif
