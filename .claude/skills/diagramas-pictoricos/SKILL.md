---
name: diagramas-pictoricos
description: Diseña diagramas de montaje pictóricos (pictográficos) en SVG para PIC, PICAXE, Raspberry Pi Pico (RP2040), ESP32, ESP8266 y Arduino (Nano v3, UNO R4 Minima) — el chip o la placa vistos desde arriba, patas rotuladas, cables de colores, piezas reconocibles (resistencia con su código de colores, LED, pulsador, USB-serie, sonda de osciloscopio), tabla «pata → qué es → a dónde va» y pasos para armarlo; también pinouts completos. Úsala siempre que haya que dibujar cómo conectar un microcontrolador o una placa de desarrollo, un pinout, un esquema de conexión para pruebas en hardware, o cuando alguien diga que un diagrama es "feo", "abstracto" o "no parece real". Use it for wiring/assembly diagrams and pictorial pinouts of PIC, PICAXE, RP2040, ESP32 and ESP8266; not for textbook schematic symbols.
---

# Diagramas pictóricos de montaje

Un diagrama de montaje responde a **«¿qué cable va a qué pata?»**. Quien lo mira debe poder armar el circuito sin traducir símbolos. Estilo tomado de PicBrnCraft (`wiki/img/icsp.png`): chip visto desde arriba, pastillas de color por función, cables de colores, tabla de patas y advertencias.

**Por qué NO un esquema de libro de texto.** Los símbolos abstractos (cajas, zigzag, triángulo de LED) obligan a traducir el dibujo al protoboard; el primer intento de las pruebas de PyxPic se hizo así y se rechazó («feos, no útiles, no parecidos a lo real»). Usa piezas reconocibles y cables por función. Un esquema simbólico solo si el usuario lo pide.

## Qué hay (en `scripts/` y `datos/`, listo para usar)
```
python scripts/diagramas_cli.py listar                      # las 12 placas/chips con datos
python scripts/diagramas_cli.py validar                     # coherencia de los datos
python scripts/diagramas_cli.py pinout <id|todos> -o DIR    # pinout completo
python scripts/diagramas_cli.py ejemplo <nombre|todos> -o DIR   # montajes de ejemplo
```
| Familia | Datos (`datos/<id>.json`) | Dibujo |
|---|---|---|
| PIC | `pic16f887`, `pic16f876a`, `pic16f628a`, `pic12f675` | DIP |
| PICAXE | `picaxe-08m2`, `picaxe-14m2`, `picaxe-20m2` | DIP |
| RP2040 | `rp2040-pico` | placa realista (USB arriba) |
| ESP32 | `esp32-devkitc-v4` | placa realista (USB arriba, girada 180° respecto a la guía de Espressif) |
| Arduino | `arduino-nano-v3`, `arduino-uno-r4-minima` | placa realista (Nano con USB mini-B arriba; UNO R4 en vista superior con cabeceras izquierda y derecha) |
| ESP8266 | `esp8266-nodemcu-v1` | placa realista (USB arriba, girada 180° respecto al mapa oficial) |

Cada JSON lleva `fuentes` (URL o documento y página) y `verificado`. **Los números de pata salen de los datos, nunca de la memoria.** Si la placa pedida no está, se añade (ver «Añadir una placa»).

## Dibujar un montaje (API)
```python
from diagramas import datos as D
from diagramas.montaje import Montaje
m = Montaje("pic16f887-led", D.cargar("pic16f887"), "Parpadeo — PIC16F887", "PDIP40 · LED en RD0", fuente="externa")
m.pullup(1)               # 10 kΩ de MCLR a VDD
m.vdd(11, 32); m.gnd(12, 31)    # TODAS las patas de alimentación
m.led(19, sonda=True)     # pata -> 330 Ω -> LED -> GND, con la sonda del osciloscopio
m.pasos = [...]; m.avisos = [...]
m.guardar("salida")
```
Bloques: `vdd`, `gnd`, `pullup`, `led(pin, sonda=True)`, `pulsador(pin, pullup_interno=False)` (con 10 kΩ externa a VDD), `usb_serie(tx, rx=None, dy=0)` (a la derecha o a la izquierda del chip), `cristal(osc1, osc2)` (4 MHz con 2 × 22 pF), `sonda(pin, etq)`, `pot(pin)`, `bus_led(pines, etq, rango)` y `bus_sw(pines, etq, rango)` (un puerto de 8 pines con un LED o un interruptor por pin; **los pines de un puerto DIP quedan a los dos lados del chip y se dibuja un haz por lado**), `i2c(scl, sda, "PCF8574", "0x20")` (el dispositivo debajo del chip; SCL y SDA pueden estar en lados opuestos, cada línea con su 4,7 kΩ a VDD) y `externo(pin, destino, destino2)` (una pata que viene de otro circuito, con sonda y caja de adaptador). Cuidado con los pines **en filas contiguas**: un LED con su sonda ocupa unas cuatro filas debajo, y los cables de VDD/VSS/MCLR de las patas vecinas pasan por ahí; elige pines separados (o del otro lado). `fuente="externa"` dibuja fuente y condensador de desacoplo; `fuente="modulo"` es para placas que se alimentan por USB. Ejemplos completos en `scripts/diagramas/ejemplos.py`. Los pines se indican por número o por nombre; en el ESP32 y el NodeMCU el dibujo usa los **nombres impresos en la placa** (no hay numeración oficial), en un DIP y en el Pico los números reales.

## Anatomía de la página (siempre)
1. El montaje en un panel blanco con borde, vista desde arriba. 2. **Tabla «Pata → Qué es → A dónde va»**. 3. **«Para armarlo»**: orientación del chip, qué unir primero (GND antes que VDD), polaridades, ajustes del instrumento. 4. **Advertencias en rojo**: lo que puede dañar algo y el límite honesto («propuesta de montaje, sin armar ni medir»). 5. `<title>`/`<desc>` y un pie con la convención de vista.

## Reglas de dibujo
- **Placas** (Pico, ESP32, NodeMCU): se dibujan **como en los renders de Wokwi** — PCB con su color, micro-USB arriba, botones, chip USB-serie, regulador, módulo Wi-Fi con su QR y su antena en meandro, agujeros de montaje y **el nombre de cada pin serigrafiado junto a su pad**. Si un dato oficial está orientado distinto (USB abajo), se gira con `dibujo.giro180` en el JSON; los nombres y su orden no cambian.
- **DIP**: cuerpo negro, muesca arriba, punto amarillo en el pin 1. Los pines 1…N/2 bajan por la izquierda y N/2+1…N suben por la derecha (el pin `n` de la derecha está en la fila `N−n`).
- **Pastillas**: «número + función» del color de la función; el cable **nace del borde exterior** de la pastilla, nunca encima (error real: tapaba todos los rótulos).
- **Colores** (el mismo en todo): VDD rojo `#dc2626`, GND oscuro `#1f2937`, MCLR/reset naranja `#e08600`, salida verde `#16a34a`, TX azul `#2563eb`, RX violeta `#7c3aed`, otra señal turquesa `#0891b2`. **El color nunca es lo único**: siempre hay texto.
- **Cables** ortogonales con **halo blanco**: un cruce se lee como puente. Rieles VDD (arriba) y GND (abajo); carriles verticales; tras el LED el cable es de **tierra**.
- **Piezas**: resistencia con **código de colores real** (330 Ω naranja-naranja-marrón; 10 kΩ marrón-negro-naranja; 4,7 kΩ amarillo-violeta-rojo); **LED**: ánodo (pata larga, +) hacia la resistencia, borde plano = cátodo (error real: salió al revés); condensador «104»; pulsador táctil; potenciómetro; módulo USB-serie con TX/RX rectos en el dibujo aunque se crucen eléctricamente; sonda del osciloscopio con su pinza a GND.
- **Alimentación duplicada**: dibuja y nombra *todos* los VDD y VSS del chip (VDD 11 y 32 en el PIC16F887).
- Instrumentos y módulos **fuera de la zona del chip**, sin tapar rieles ni rótulos.

## Particularidades por familia (verificadas; ver `notas` y `advertencias` de cada JSON)
- **PIC**: MCLR con 10 kΩ a VDD si MCLRE está activo; el PIC16F876A **no tiene oscilador interno** (cristal de 4 MHz con dos condensadores de 22 pF en OSC1/OSC2); el PIC12F675 no tiene UART y sus pines arrancan analógicos.
- **PICAXE**: C.5 y C.3 (08M2, 14M2) y C.6 (20M2) son solo entrada; «Serial In/Out» son las patas de descarga. **El circuito de descarga no se dibuja** (no está verificado): remitir al manual 1 de PICAXE.
- **RP2040 (Pico)**: GPIO de 3,3 V que **no toleran 5 V**; alimentada por USB (VBUS) o VSYS; 3V3(OUT) máx. ~300 mA; GP25 es el LED de la placa.
- **ESP32-DevKitC V4**: GPIO6–11 (D0–D3, CMD, CLK) son de la flash: no usar; IO34/35/VP/VN solo entrada; IO0 = arranque; 3,3 V, no tolera 5 V. Evitar IO0, IO2, IO12, IO15 para entradas/salidas externas al arrancar.
- **Arduino Nano (v3, ATmega328P)**: 5 V; máx. 20 mA por pin y 50 mA en 3V3; VIN 7–12 V; A6 y A7 son solo analógicas; LED_BUILTIN = D13. Verificado en el pinout oficial A000005; A4/A5 = I²C, D2/D3 = interrupciones y SCK/MISO/MOSI/SS **no figuran** en ese PDF (se anotan como conocimiento estándar del ATmega328P) y `verificado` es «parcial».
- **Arduino UNO R4 Minima**: placa de **5 V**; máx. **8 mA por pin y 60 mA en total** (el LED con ≥330 Ω); A4/A5 son los mismos pines que D14/SDA y D15/SCL; VIN 6–24 V; USB-C. Solo el Minima: el **UNO R4 WiFi no se verificó**.
- **ESP8266 (NodeMCU v1.0)**: GPIO0 (D3), GPIO2 (D4) y GPIO15 (D8) fijan el arranque; D0 (GPIO16) sin interrupción ni PWM/I2C; A0 admite 0–3,3 V por su divisor; 3,3 V: **tratar como no tolerante a 5 V** (la tolerancia no se confirmó en las fuentes leídas).

## Añadir una placa o chip
1. Localiza una **fuente oficial** (datasheet con página, guía de la placa, diagrama del fabricante). Si es una imagen, **ábrela y léela** (la herramienta de lectura de imágenes sirve); no rellenes de memoria. Lo que no puedas confirmar se marca `NO CONFIRMADO` y no se dibuja.
2. Añade el JSON a `datos/` (o una función en `herramientas/generar_datos.py`): `id`, `nombre`, `familia`, `tipo` (`dip` o `modulo`), `pines` (`n`, `nombre`, `funciones`, `tipo`, `entrada`; en módulos también `lado` y `fila` desde arriba), `notas`, `advertencias`, `fuentes`, `verificado`. Un módulo necesita `dibujo.estilo` (`pico`, `esp32-devkitc`, `nodemcu`; para otro, añade su estilo en `placas.py`).
3. `python scripts/diagramas_cli.py validar` y una prueba en `tests/` con 2–3 valores comprobados a mano contra la fuente.

## Verificar (obligatorio, mirando la imagen)
1. Generar y validar el XML (los tests lo hacen: `python -m unittest discover -s tests`).
2. **Renderizar y mirar**: `msedge --headless --disable-gpu --screenshot=out.png --window-size=1500,900 file:///ruta.svg` y abrir el PNG con la herramienta de lectura de imágenes. Buscar rótulos tapados, texto solapado, cables que atraviesan cajas, LED/polaridades, TX/RX emparejados, texto cortado.
3. Comparar cada número de pata con el JSON/fuente y que la tabla repita lo dibujado.
4. Con decenas de diagramas, **pedir el visto bueno con 2** antes de generar el resto.

## Honestidad
Es un **diagrama de montaje, no una fotografía**; los valores de componentes son típicos y, si no se ha armado ni medido, **el dibujo lo dice**. No presentes como probado lo que es una propuesta. Si un chip no admite lo que se pide (sin ADC, sin UART, sin oscilador interno), se adapta u omite el diagrama.

## Notas de entorno
- Scripts Python largos con comillas: escríbelos a un archivo con la herramienta de escritura y ejecútalos; un `python - <<'EOF'` con muchas comillas puede ser rechazado por el shell.
- Respeta los finales de línea (CRLF/LF) del archivo al editar por script.
