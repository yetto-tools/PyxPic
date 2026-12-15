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

' SPI por software, modo 0, MSB primero. Pines del encapsulado DIP-28.
SYMBOL sck = B.0             ' pin 21 -> SCK
SYMBOL sda = B.1             ' pin 22 -> SDA (datos, no I2C)
SYMBOL dc = B.2              ' pin 23 -> DC
SYMBOL reset_tft = B.3       ' pin 24 -> RES
DIM dato AS BYTE
DIM bits AS BYTE
DIM pixel AS WORD
DIM rojo AS BYTE
DIM azul AS BYTE

LOW sck
LOW sda
LOW dc
HIGH reset_tft
PAUSE 50
LOW reset_tft
PAUSE 20
HIGH reset_tft
PAUSE 150

dato = $01                   ' SWRESET
GOSUB comando
PAUSE 150
dato = $11                   ' SLPOUT
GOSUB comando
PAUSE 150
dato = $3A                   ' COLMOD: RGB565, dos bytes por pixel
GOSUB comando
dato = $55
GOSUB datos
dato = $36                   ' MADCTL: orientacion inicial
GOSUB comando
dato = $00
GOSUB datos
dato = $21                   ' inversion de colores habitual en paneles IPS
GOSUB comando
dato = $13                   ' modo normal
GOSUB comando
PAUSE 10
dato = $29                   ' pantalla encendida
GOSUB comando
PAUSE 100

' Ventana completa: columnas y filas 0..239, sin desplazamiento.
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
dato = $2C                   ' escritura continua de pixeles
GOSUB comando

' Tres franjas de 240 x 80: rojo, verde y azul en RGB565.
rojo = $F8
azul = $00
GOSUB franja
rojo = $07
azul = $E0
GOSUB franja
rojo = $00
azul = $1F
GOSUB franja
END

franja:
  FOR pixel = 1 TO 19200
    dato = rojo
    GOSUB datos
    dato = azul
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
