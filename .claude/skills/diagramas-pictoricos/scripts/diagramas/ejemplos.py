"""Diagramas de montaje de ejemplo, uno por familia. Son PROPUESTAS de montaje: ninguno se ha armado ni medido."""
from . import datos as D
from .montaje import Montaje

AVISO_PROPUESTA = "Diagrama de montaje propuesto, no una fotografía: todavía sin armar ni medir. Los valores de los componentes son típicos."


def pic16f887_led(salida):
    d = D.cargar("pic16f887")
    m = Montaje("pic16f887-led", d, "Parpadeo de un LED — PIC16F887", "PDIP40 · reloj INTOSC 4 MHz · LED en RD0 (pin 19)", fuente="externa")
    m.pullup(1)
    m.vdd(11, 32)
    m.gnd(12, 31)
    m.led(19, sonda=True)
    m.pasos = ["Sin alimentar, coloca el PIC con la muesca hacia arriba: el pin 1 queda arriba a la izquierda.",
               "Conecta los DOS pines VDD (11 y 32) y los DOS VSS (12 y 31): la alimentación está repartida.",
               "El LED lleva la pata larga (ánodo, +) hacia la resistencia y la corta (cátodo, borde plano) a GND.",
               "Sonda del osciloscopio en ×10: la punta al pin 19 y la pinza a GND.",
               "Alimenta a 3,3 V y comprueba VDD−GND con el multímetro antes de grabar."]
    m.avisos = [AVISO_PROPUESTA]
    return m.guardar(salida)


def pic16f887_uart(salida):
    d = D.cargar("pic16f887")
    m = Montaje("pic16f887-uart", d, "UART a 9600 8N1 — PIC16F887", "PDIP40 · TX en RC6 (pin 25) y RX en RC7 (pin 26) · alimentado por el adaptador USB-serie", fuente="modulo")
    m.pullup(1)
    m.vdd(11, 32)
    m.gnd(12, 31)
    m.usb_serie(25, 26)
    m.pasos = ["Coloca el PIC con la muesca hacia arriba y conecta los dos VDD (11, 32) y los dos VSS (12, 31).",
               "Cruza los datos: TX del PIC (pin 25) a RXD del adaptador; RX del PIC (pin 26) a TXD del adaptador.",
               "Alimenta el PIC con el 3V3 del adaptador y une las tierras.",
               "En el PC abre el puerto COM del adaptador a 9600 baudios, 8 bits, sin paridad, 1 de parada."]
    m.avisos = ["Niveles TTL: no conectes un RS-232 directo.", AVISO_PROPUESTA]
    return m.guardar(salida)


def picaxe_08m2_led(salida):
    d = D.cargar("picaxe-08m2")
    m = Montaje("picaxe-08m2-led", d, "LED en un PICAXE-08M2", "DIL8 · LED en C.2 (pata 5) · alimentación de 3 a 5 V", fuente="externa", etq_fuente="4,5 V")
    m.vdd(1)
    m.gnd(8)
    m.led(5)
    m.pasos = ["Coloca el chip con la muesca hacia arriba: la pata 1 (+V) queda arriba a la izquierda.",
               "Une +V (pata 1) a 3 V, 4,5 V o 5 V y 0V (pata 8) a tierra.",
               "El LED va en C.2 (pata 5) con 330 Ω: ánodo (pata larga) hacia la resistencia, cátodo a 0V.",
               "Programa desde PICAXE Editor con el cable de descarga (ver la advertencia)."]
    m.avisos = ["El circuito de descarga (cable serie en las patas «Serial In» y «Serial Out») NO se dibuja aquí: consúltalo en el manual 1 de PICAXE.", AVISO_PROPUESTA]
    return m.guardar(salida)


def pico_led_pulsador(salida):
    d = D.cargar("rp2040-pico")
    m = Montaje("rp2040-pico-led-pulsador", d, "LED y pulsador en la Raspberry Pi Pico", "Pico · LED en GP15 (pin 20) · pulsador en GP10 (pin 14) · alimentada por USB", fuente="modulo")
    m.gnd(18)
    m.led(20)
    m.pulsador(14)
    m.pasos = ["Alimenta la Pico por su USB (la placa genera los 3,3 V): no hace falta fuente externa.",
               "LED en GP15 (pin 20) con 330 Ω: ánodo (pata larga) hacia la resistencia, cátodo a un pin GND (pin 18).",
               "Pulsador entre GP10 (pin 14) y GND: activa la resistencia pull-up interna del pin en tu programa (no lleva resistencia externa).",
               "El pulsador pulsado lee 0; sin pulsar, 1."]
    m.avisos = ["Los GPIO de la Pico son de 3,3 V y NO toleran 5 V.", AVISO_PROPUESTA]
    return m.guardar(salida)


def esp32_led_pulsador(salida):
    d = D.cargar("esp32-devkitc-v4")
    m = Montaje("esp32-devkitc-led-pulsador", d, "LED y pulsador en el ESP32-DevKitC V4", "J3: LED en IO22 y pulsador en IO19 · alimentado por USB", fuente="modulo")
    m.gnd(20)
    m.led(22)
    m.pulsador(27)
    m.pasos = ["Alimenta la placa por su micro-USB.",
               "LED en IO22 (J3 pin 3) con 330 Ω: ánodo (pata larga) hacia la resistencia, cátodo a GND (J3 pin 1).",
               "Pulsador entre IO19 (J3 pin 8) y GND, con la pull-up interna activada en tu programa.",
               "Evita IO0, IO2, IO12 e IO15 para esto (pines de arranque) y no uses D0-D3, CMD ni CLK (flash)."]
    m.avisos = ["Los GPIO del ESP32 son de 3,3 V y NO toleran 5 V.", AVISO_PROPUESTA]
    return m.guardar(salida)


def nodemcu_led_pulsador(salida):
    d = D.cargar("esp8266-nodemcu-v1")
    m = Montaje("esp8266-nodemcu-led-pulsador", d, "LED y pulsador en el NodeMCU v1.0 (ESP8266)", "LED en D1 (GPIO5) y pulsador en D6 (GPIO12) · alimentado por USB", fuente="modulo")
    m.gnd(29)
    m.led(17)
    m.pulsador(24)
    m.pasos = ["Alimenta la placa por su micro-USB.",
               "LED en D1 (GPIO5) con 330 Ω: ánodo (pata larga) hacia la resistencia, cátodo a GND.",
               "Pulsador entre D6 (GPIO12) y GND, con la pull-up interna activada en tu programa.",
               "No conectes nada que fuerce un nivel en D3 (GPIO0), D4 (GPIO2) o D8 (GPIO15) al arrancar."]
    m.avisos = ["Los GPIO del ESP8266 son de 3,3 V: no los conectes a 5 V (no se confirmó su tolerancia).", AVISO_PROPUESTA]
    return m.guardar(salida)


def arduino_nano_led_pulsador(salida):
    d = D.cargar("arduino-nano-v3")
    m = Montaje("arduino-nano-led-pulsador", d, "LED y pulsador en el Arduino Nano", "Nano · LED en D9 (con resistencia) y pulsador en D4 · alimentado por USB", fuente="modulo")
    m.gnd(27)
    m.led(19)
    m.pulsador(24)
    m.pasos = ["Alimenta la placa por su mini-USB.",
               "LED en D9 con 330 Ω: ánodo (pata larga) hacia la resistencia, cátodo a GND.",
               "Pulsador entre D4 y GND, con la pull-up interna activada en tu programa (INPUT_PULLUP).",
               "El pulsador pulsado lee LOW; sin pulsar, HIGH."]
    m.avisos = ["Máximo 20 mA por pin: la resistencia de 330 Ω lo respeta.", AVISO_PROPUESTA]
    return m.guardar(salida)


def arduino_uno_r4_led_pulsador(salida):
    d = D.cargar("arduino-uno-r4-minima")
    m = Montaje("arduino-uno-r4-led-pulsador", d, "LED y pulsador en el Arduino UNO R4 Minima", "UNO R4 Minima · LED en D9 y pulsador en D4 · alimentado por USB-C", fuente="modulo")
    m.gnd(18)
    m.led(23)
    m.pulsador(28)
    m.pasos = ["Alimenta la placa por su USB-C (o por el jack, de 6 a 24 V).",
               "LED en D9 con 330 Ω: ánodo (pata larga) hacia la resistencia, cátodo a GND.",
               "Pulsador entre D4 y GND, con la pull-up interna activada en tu programa (INPUT_PULLUP).",
               "El pulsador pulsado lee LOW; sin pulsar, HIGH."]
    m.avisos = ["Máximo 8 mA por pin y 60 mA en total (PDF oficial): con 330 Ω un LED rojo toma unos 4 mA, dentro del límite.", AVISO_PROPUESTA]
    return m.guardar(salida)


EJEMPLOS = {"pic16f887-led": pic16f887_led, "pic16f887-uart": pic16f887_uart, "picaxe-08m2-led": picaxe_08m2_led, "rp2040-pico-led-pulsador": pico_led_pulsador,
            "esp32-devkitc-led-pulsador": esp32_led_pulsador, "esp8266-nodemcu-led-pulsador": nodemcu_led_pulsador,
            "arduino-nano-led-pulsador": arduino_nano_led_pulsador, "arduino-uno-r4-led-pulsador": arduino_uno_r4_led_pulsador}


def generar(que, salida):
    nombres = list(EJEMPLOS) if que == "todos" else [que]
    for n in nombres:
        if n not in EJEMPLOS:
            raise KeyError(f"ejemplo desconocido '{n}'. Disponibles: {', '.join(EJEMPLOS)}")
    return [EJEMPLOS[n](salida) for n in nombres]
