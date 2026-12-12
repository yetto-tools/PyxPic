#pragma device 18F2550
' Blink en RB0 (pin 21) y RA5 (pin 7), cristal de 20 MHz.
' PyxPic todavia NO compila PIC18: este proyecto queda listo para cuando exista el backend.

#pragma config PLLDIV = 5
#pragma config CPUDIV = OSC1_PLL2
#pragma config FCMEN = OFF
#pragma config IESO = OFF
#pragma config PWRT = ON
#pragma config BOR = ON
#pragma config WDT = OFF
#pragma config MCLRE = ON
#pragma config PBADEN = OFF
#pragma config LVP = OFF
#pragma config XINST = OFF

CLOCK CRYSTAL 20MHZ

OUTPUT B.0
OUTPUT A.5
DO
  TOGGLE B.0
  TOGGLE A.5
  PAUSE 500
LOOP
