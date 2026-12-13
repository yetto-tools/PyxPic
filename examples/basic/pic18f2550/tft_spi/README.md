# TFT GMT130-V1.0 con PIC18F2550

Ejemplo en PyxPic BASIC para una pantalla ST7789 de 240 × 240 y siete pines. Inicializa la pantalla y dibuja tres franjas horizontales: roja, verde y azul. Usa RGB565 (65 536 colores posibles) y envía los píxeles directamente, sin guardar una imagen completa en la RAM del PIC. La transferencia es SPI por software, modo 0 y bit más significativo primero; puede tardar en llenar la pantalla.

## Conexiones

Vistas de montaje, según cómo se haga la conversión de nivel: [con módulo conversor de 4 canales](diagrama-conversor.svg) o [con divisores resistivos](diagrama-pictografico.svg).

La tabla corresponde al PIC18F2550 **DIP de 28 patas**. La numeración física cambia en otros encapsulados.

| Pantalla | Conexión |
|---|---|
| GND | Tierra común |
| VCC | Fuente regulada de 3,3 V para el módulo |
| SCK | RB0, pata 21, mediante conversor de nivel 5 V → 3,3 V |
| SDA | RB1, pata 22, mediante conversor de nivel 5 V → 3,3 V |
| RES | RB3, pata 24, mediante conversor de nivel 5 V → 3,3 V |
| DC | RB2, pata 23, mediante conversor de nivel 5 V → 3,3 V |
| BLK | Control de retroiluminación: conectar a 3,3 V si el circuito de la placa admite ese control |

Alimente el PIC a 5 V para este ejemplo de 20 MHz y use un conversor de nivel unidireccional adecuado para las cuatro señales de salida. **No aplique directamente 5 V a las entradas de la pantalla** sin verificar que su placa concreta lo permita; que VCC acepte 5 V no demuestra que sus entradas sean tolerantes a 5 V. Confirme la alimentación y el circuito de BLK de su módulo: algunas variantes incorporan componentes diferentes. Si BLK controla directamente un LED, necesita limitación de corriente apropiada. El ST7789V especifica E/S de hasta 3,3 V en condiciones de funcionamiento ([hoja de datos](https://dl.espressif.com/dl/schematics/ST7789V_SPEC_V1.0.pdf)).

El conector de este módulo no expone CS: reserve las líneas SCK y SDA para la pantalla, pues no se puede deseleccionar desde el PIC. SDA es la entrada de datos SPI, no una conexión I²C. El [fabricante describe los siete pines](https://goldenmorninglcd.com/es/m%C3%B3dulo-de-pantalla-tft/1.3-pulgadas-240x240-st7789-gmt130-v1.0/).

Para el PIC: VDD pata 20 a 5 V; VSS patas 8 y 19 a tierra; MCLR pata 1 a 5 V mediante una resistencia de 10 kΩ. Coloque desacoplo de 100 nF cerca de VDD/VSS y conecte el condensador de VUSB según la hoja de datos de Microchip. Conecte un cristal de 20 MHz entre OSC1 pata 9 y OSC2 pata 10, con los condensadores de carga adecuados al cristal. La tierra de 5 V y la de 3,3 V deben estar unidas.

## Compilar y probar

Desde esta carpeta, con PyxPic instalado:

```powershell
pyxpic build main.bas -o main.hex
```

Grabe `main.hex` en el PIC, conecte el circuito y enciéndalo. Tras la inicialización aparecerán las franjas, una después de otra. El proyecto fija un cristal de 20 MHz, WDT y LVP desactivados y MCLR habilitado; si cambia el reloj físico, actualice la declaración y configuración del programa.

Si solo se ve la luz de fondo, revise alimentación, tierra común, conversores y orden de pines. Algunos paneles ST7789 requieren otro desplazamiento de ventana, orientación o inversión de color: este ejemplo usa coordenadas 0–239, `MADCTL = $00` e inversión activada. Si los colores aparecen invertidos, pruebe el comando `$20` en lugar de `$21`. Si la imagen aparece desplazada, consulte el desplazamiento de memoria de su variante antes de cambiar `$2A` y `$2B`.

La compilación se verificó con PyxPic; el circuito y la imagen no se han comprobado en hardware físico.

## Animación y medición de FPS

`animacion.bas` usa las mismas conexiones y muestra un cuadrado rojo de 16 × 16 píxeles que rebota horizontalmente. Primero limpia toda la pantalla, lo que puede tardar; después solo escribe el cuadrado y borra su posición anterior. Compile con `pyxpic build animacion.bas -o animacion.hex` y grabe ese HEX.

Para medir la velocidad real, RB4 (pata 25 del DIP) cambia de estado una vez por cuadro. Conecte la punta de un osciloscopio a RB4 y su pinza a GND común; la señal llega a 5 V. **FPS = 2 × frecuencia medida en RB4**, porque un ciclo completo contiene dos cambios de estado. Por ejemplo, 5 Hz corresponden a 10 FPS. La cifra medida incluye dibujo, borrado y la pausa de 20 ms, pero no la limpieza inicial. Sin instrumento, puede contar los rebotes y cronometrarlos; no hay un contador de FPS dibujado en la pantalla.

La pausa de 20 ms por sí sola limita la animación a menos de 50 FPS; el SPI por software y el dibujo reducen la velocidad real. No se ha medido en hardware. Este método puede mostrar parpadeo porque borra y vuelve a dibujar; SPI por hardware y la actualización de una franja menor pueden mejorar el rendimiento.
