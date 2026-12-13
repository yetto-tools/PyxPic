#pragma device 18F2550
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

' Mismas conexiones de main.bas: SPI por software, modo 0.
SYMBOL sck = B.0
SYMBOL sda = B.1
SYMBOL dc = B.2
SYMBOL reset_tft = B.3
SYMBOL marca_fps = B.4       ' pin 25: cambia de estado una vez por cuadro
DIM dato AS BYTE
DIM bits AS BYTE
DIM pixel AS WORD
DIM color_alto AS BYTE
DIM color_bajo AS BYTE
DIM x AS BYTE
DIM x_fin AS BYTE
DIM direccion AS BYTE

LOW sck
LOW sda
LOW dc
LOW marca_fps
HIGH reset_tft
PAUSE 50
LOW reset_tft
PAUSE 20
HIGH reset_tft
PAUSE 150
dato = $01
GOSUB comando
PAUSE 150
dato = $11
GOSUB comando
PAUSE 150
dato = $3A
GOSUB comando
dato = $55
GOSUB datos
dato = $36
GOSUB comando
dato = $00
GOSUB datos
dato = $21
GOSUB comando
dato = $13
GOSUB comando
PAUSE 10
dato = $29
GOSUB comando
PAUSE 100

' Limpiar la pantalla completa una vez, sin framebuffer.
dato = $2A
GOSUB comando
dato = 0
GOSUB datos
GOSUB datos
GOSUB datos
dato = 239
GOSUB datos
dato = $2B
GOSUB comando
dato = 0
GOSUB datos
GOSUB datos
GOSUB datos
dato = 239
GOSUB datos
dato = $2C
GOSUB comando
FOR pixel = 1 TO 57600
  dato = 0
  GOSUB datos
  dato = 0
  GOSUB datos
NEXT pixel

' Cuadrado rojo de 16 x 16, rebotando sobre fondo negro.
x = 0
direccion = 0
DO
  TOGGLE marca_fps
  color_alto = $F8
  color_bajo = $00
  GOSUB cuadrado
  PAUSE 20
  color_alto = 0
  color_bajo = 0
  GOSUB cuadrado
  IF direccion = 0 THEN
    IF x >= 220 THEN
      direccion = 1
      x = x - 4
    ELSE
      x = x + 4
    ENDIF
  ELSE
    IF x = 0 THEN
      direccion = 0
      x = x + 4
    ELSE
      x = x - 4
    ENDIF
  ENDIF
LOOP

cuadrado:
  x_fin = x + 15
  dato = $2A
  GOSUB comando
  dato = 0
  GOSUB datos
  dato = x
  GOSUB datos
  dato = 0
  GOSUB datos
  dato = x_fin
  GOSUB datos
  dato = $2B
  GOSUB comando
  dato = 0
  GOSUB datos
  dato = 100
  GOSUB datos
  dato = 0
  GOSUB datos
  dato = 115
  GOSUB datos
  dato = $2C
  GOSUB comando
  FOR pixel = 1 TO 256
    dato = color_alto
    GOSUB datos
    dato = color_bajo
    GOSUB datos
  NEXT pixel
  RETURN

comando:
  LOW dc
  GOSUB enviar
  RETURN
datos:
  HIGH dc
  GOSUB enviar
  RETURN
enviar:
  FOR bits = 1 TO 8
    LOW sck
    IF dato & $80 THEN
      HIGH sda
    ELSE
      LOW sda
    ENDIF
    HIGH sck
    dato = dato << 1
  NEXT bits
  LOW sck
  RETURN
