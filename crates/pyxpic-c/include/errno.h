/* <errno.h> de PyxPic: los mismos valores que XC8. `errno` es una variable global de la biblioteca. */
#ifndef _ERRNO_H_
#define _ERRNO_H_

#define ENOMEM 12
#define EINVAL 22
#define EDOM 33
#define ERANGE 34
#define EOVERFLOW 75
#define EILSEQ 84
#define ENOSYS 89

extern int errno;

#endif
