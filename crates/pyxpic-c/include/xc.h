/* <xc.h> de PyxPic (escrito para PyxPic; no es el de XC8). Los registros salen del encabezado del dispositivo del DFP de Microchip. */
#ifndef _XC_H_
#define _XC_H_

#include <stdint.h>
#include <stdbool.h>
#include <stddef.h>
#include <__device.h>

/* Intrinsecos: el compilador los reconoce por su nombre. */
extern void __nop(void);
extern void _delay(uint32_t ciclos);
extern void __clrwdt(void);
extern void __sleep(void);

#define NOP() __nop()
#define CLRWDT() __clrwdt()
#define SLEEP() __sleep()
#define di() (INTCONbits.GIE = 0)
#define ei() (INTCONbits.GIE = 1)

/* Esperas: ciclos de instruccion (Fosc/4). _XTAL_FREQ lo define el programa. */
#define __delay_ms(x) _delay((unsigned long)((x)*(_XTAL_FREQ/4000.0)))
#define __delay_us(x) _delay((unsigned long)((x)*(_XTAL_FREQ/4000000.0)))

#endif
