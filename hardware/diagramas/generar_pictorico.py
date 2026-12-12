#!/usr/bin/env python3
"""Diagramas de montaje pictoricos de las pruebas en hardware (docs/pruebas-hardware.md, #96): T01 a T09 en los PIC que las admiten.

    DIAGRAMAS_SKILL=RUTA/skills/diagramas-pictoricos/scripts python hardware/diagramas/generar_pictorico.py

Usa la skill «diagramas-pictoricos» (https://github.com/yetto-tools/skill-diagramas): su biblioteca dibuja el chip, las piezas y los cables, y sus datos
(`datos/*.json`) traen los pines de cada PIC con su fuente. Aqui solo se dice QUE va a cada pin en cada prueba. Sin DIAGRAMAS_SKILL se busca la skill en
~/.claude/skills y en .claude/skills de este repositorio.
"""
import os
import sys

AQUI = os.path.dirname(os.path.abspath(__file__))


def _buscar_skill():
    candidatos = [os.environ.get("DIAGRAMAS_SKILL"), os.path.join(os.path.expanduser("~"), ".claude", "skills", "diagramas-pictoricos", "scripts"),
                  os.path.join(AQUI, "..", "..", ".claude", "skills", "diagramas-pictoricos", "scripts")]
    for c in candidatos:
        if c and os.path.isdir(os.path.join(c, "diagramas")):
            return os.path.abspath(c)
    sys.exit("No encuentro la skill diagramas-pictoricos: clona https://github.com/yetto-tools/skill-diagramas e indica DIAGRAMAS_SKILL=RUTA/skills/diagramas-pictoricos/scripts")


sys.path.insert(0, _buscar_skill())
from diagramas import datos as D  # noqa: E402
from diagramas import pinout  # noqa: E402
from diagramas.montaje import Montaje  # noqa: E402

AVISO = "Diagrama de montaje propuesto, no una fotografía: todavía sin armar ni medir. Los valores de los componentes son típicos: confírmalos con tu alimentación."

# pines por PIC (numeros reales del paquete DIP, de los datos de la skill: Device Packs de PyxPic y DS41190G p.4)
PICS = {
    "887": dict(id="pic16f887", mclr=1, vdd=[11, 32], vss=[12, 31], led=19, boton=33, tx=25, rx=26, pot=2, pwm=17, scl=18, sda=23, reloj="INTOSC 4 MHz (interno)", n=40),
    "876a": dict(id="pic16f876a", mclr=1, vdd=[20], vss=[8, 19], osc=(9, 10), led=28, boton=6, tx=17, rx=18, pot=2, pwm=13, scl=14, sda=15, reloj="cristal de 4 MHz", n=28),
    "628a": dict(id="pic16f628a", mclr=4, vdd=[14], vss=[5], led=6, boton=10, tx=8, rx=7, pwm=9, reloj="INTOSC 4 MHz (interno)", n=18),
    "675": dict(id="pic12f675", mclr=4, vdd=[1], vss=[8], led=5, boton=3, reloj="INTOSC 4 MHz (interno)", n=8),
}
# puertos de 8 pines (T03, T09): numeros de pata de PORTB/PORTC/PORTD
PUERTOS = {
    "887": dict(sw=list(range(33, 41)), sw_etq="PORTB", sw_rango="33-40", leds=[19, 20, 21, 22, 27, 28, 29, 30], leds_etq="PORTD", leds_rango="19-22, 27-30"),
    "876a": dict(sw=list(range(21, 29)), sw_etq="PORTB", sw_rango="21-28", leds=list(range(11, 19)), leds_etq="PORTC", leds_rango="11-18"),
    "628a": dict(leds=list(range(6, 14)), leds_etq="PORTB", leds_rango="6-13"),
}


def _m(id_, clave, titulo, detalle, fuente="externa"):
    p = PICS[clave]
    d = D.cargar(p["id"])
    m = Montaje(id_, d, f"{titulo} — {d['nombre']}", f"{d['paquete']} · reloj {p['reloj']} · {detalle}", fuente=fuente)
    m.pullup(p["mclr"])
    m.vdd(*p["vdd"])
    m.gnd(*p["vss"])
    if "osc" in p:
        m.cristal(*p["osc"])
    return m, d, p


def _pasos_base(p, fuente_externa=True):
    pasos = ["Sin alimentar, coloca el PIC con la muesca hacia arriba: el pin 1 queda arriba a la izquierda."]
    vdd = " y ".join(map(str, p["vdd"]))
    vss = " y ".join(map(str, p["vss"]))
    pasos.append(f"Conecta {'los DOS pines VDD' if len(p['vdd']) > 1 else 'VDD'} ({vdd}) y {'los DOS' if len(p['vss']) > 1 else ''} VSS ({vss}); MCLR (pin {p['mclr']}) lleva 10 kΩ a VDD.".replace("  ", " "))
    if "osc" in p:
        pasos.append("El PIC16F876A no tiene oscilador interno: pon el cristal de 4 MHz entre OSC1 y OSC2 (pines 9 y 10) y un condensador de 22 pF de cada uno a GND.")
    return pasos


def _led_pasos(p):
    return [f"El LED va en el pin {p['led']} con 330 Ω: ánodo (pata larga, +) hacia la resistencia y cátodo (borde plano) a GND.",
            "Sonda del osciloscopio en ×10 (Menú → Canal → Sonda → 10X): la punta al pin del LED y la pinza a GND."]


def _alimentar(fuente):
    return "Alimenta a 3,3 V y comprueba VDD−GND con el multímetro del DSO3D12 antes de grabar." if fuente == "externa" else "Alimenta el PIC con el 3V3 del adaptador USB-serie (es la configuración probada en #16)."


def t01(clave, salida):
    m, d, p = _m(f"T01-parpadeo-{clave}", clave, "T01 · Parpadeo de un LED", f"LED en el pin {PICS[clave]['led']} · 500 ms encendido y 500 ms apagado")
    m.led(p["led"], sonda=True)
    m.pasos = _pasos_base(p) + _led_pasos(p) + [_alimentar("externa") + " Esperado: período de 1,000 s."]
    m.avisos = [AVISO] + (["PIC12F675: ANSEL = 0 (los pines arrancan como analógicos); GP3 es MCLR con MCLRE = ON."] if clave == "675" else [])
    return m.guardar(salida)


def t02(clave, salida):
    m, d, p = _m(f"T02-pulsador-{clave}", clave, "T02 · Pulsador y LED", f"pulsador en el pin {PICS[clave]['boton']} y LED en el pin {PICS[clave]['led']}")
    m.led(p["led"], sonda=True)
    m.pulsador(p["boton"], pullup_interno=False)
    m.pasos = _pasos_base(p) + _led_pasos(p)[:1] + [f"Pulsador entre el pin {p['boton']} y GND con 10 kΩ a VDD: en reposo lee 1 y pulsado 0.",
                                                    "Sonda ×10 en el LED (CH1); si tu DSO3D12 tiene el canal 2 encendido, ponlo en el pin del pulsador para ver los rebotes.", _alimentar("externa")]
    m.avisos = [AVISO] + (["PIC12F675: ANSEL = 0 para leer GP4 como digital y manejar GP2 como salida digital."] if clave == "675" else [])
    return m.guardar(salida)


def _uart(m, p):
    # en el PIC16F628A el adaptador queda a la izquierda, bajo el cable de VSS: se baja un poco para que no lo tape
    m.usb_serie(p["tx"], p["rx"], dy=40 if p["id"] == "pic16f628a" else 0)


def _pasos_uart(p):
    return [f"Cruza los datos: TX del PIC (pin {p['tx']}) a RXD del adaptador; RX del PIC (pin {p['rx']}) a TXD del adaptador.",
            "Alimenta el PIC con el 3V3 del adaptador y une las tierras.", "En el PC abre el puerto COM del adaptador a 9600 baudios, 8 bits, sin paridad, 1 de parada."]


def t04(clave, salida, id_="T04-uart", titulo="T04 · UART a 9600 8N1", extra=""):
    m, d, p = _m(f"{id_}-{clave}", clave, titulo, f"TX en el pin {PICS[clave]['tx']} y RX en el pin {PICS[clave]['rx']} · alimentado por el adaptador USB-serie", fuente="modulo")
    _uart(m, p)
    m.pasos = _pasos_base(p) + _pasos_uart(p) + ([extra] if extra else [])
    m.avisos = ["Niveles TTL: no conectes un RS-232 directo.", AVISO]
    return m.guardar(salida)


def t05(clave, salida):
    if clave == "675":
        m, d, p = _m("T05-eeprom-675", "675", "T05 · EEPROM: contador que sobrevive al apagado", "el contador se ve como destellos del LED en GP2 (pin 5)")
        m.led(p["led"])
        m.pasos = _pasos_base(p) + [_led_pasos(p)[0], "Programa: lee el contador de la EEPROM, hace N destellos (N = contador), lo incrementa y lo guarda.",
                                    "Enciende, cuenta los destellos, apaga y enciende otra vez: el contador debe haber subido en 1 y conservarse tras apagar."]
        m.avisos = ["El PIC12F675 no tiene UART, por eso el contador se lee en el LED.", AVISO]
        return m.guardar(salida)
    return t04(clave, salida, "T05-eeprom", "T05 · EEPROM: contador que sobrevive al apagado",
               "Programa: lee el contador de la EEPROM, lo envía por UART, lo incrementa y lo guarda. Encender, apagar y encender: 9, 10, 11… como en la prueba del K150 (#16).")


def t06(clave, salida):
    m, d, p = _m(f"T06-adc-{clave}", clave, "T06 · ADC a UART", f"potenciómetro en AN0 (pin {PICS[clave]['pot']}) · valor por UART a 9600 8N1", fuente="modulo")
    _uart(m, p)
    m.pot(p["pot"])
    m.pasos = _pasos_base(p) + [f"Potenciómetro de 10 kΩ: extremos a VDD y GND y cursor a AN0 (pin {p['pot']})."] + _pasos_uart(p) + [
        "Mide la tensión del cursor con el multímetro del DSO3D12 y compárala con el valor que llega por UART."]
    m.avisos = ["Niveles TTL: no conectes un RS-232 directo.", AVISO]
    return m.guardar(salida)


def t07(clave, salida):
    m, d, p = _m(f"T07-pwm-{clave}", clave, "T07 · PWM con CCP", f"salida CCP1 en el pin {PICS[clave]['pwm']}")
    m.sonda(p["pwm"], etq="PWM (CCP1)")
    m.pasos = _pasos_base(p) + [f"La salida del PWM es CCP1 en el pin {p['pwm']}: sonda ×10 del osciloscopio directamente en el pin y pinza a GND.",
                                "Usa la medición automática del DSO3D12 (frecuencia y ciclo de trabajo), con la referencia y con PyxPic y los mismos ajustes.", _alimentar("externa")]
    m.avisos = [AVISO]
    return m.guardar(salida)


def t03(clave, salida):
    pu = PUERTOS[clave]
    detalle = "copia de un puerto de interruptores a otro de LED" if "sw" in pu else "patrón en un puerto de LED"
    m, d, p = _m(f"T03-puerto-{clave}", clave, "T03 · Puerto completo (#53)", detalle)
    if "sw" in pu:
        m.bus_sw(pu["sw"], pu["sw_etq"], pu["sw_rango"])
    m.bus_led(pu["leds"], pu["leds_etq"], pu["leds_rango"])
    pasos = _pasos_base(p)
    if "sw" in pu:
        pasos.append(f"Entrada: 8 interruptores DIP en {pu['sw_etq']} (pines {pu['sw_rango']}), cada uno a GND y con 10 kΩ a VDD. Salida: 8 LED, cada uno con su resistencia de 330 Ω, en {pu['leds_etq']} (pines {pu['leds_rango']}); los 8 cátodos van a una tierra común (GND).")
        pasos.append("Programa: PORTB.input(); PORTD.output(); PORTD.write(PORTB.read()) y luego PORTD.write(x, máscara). Comprueba LED por LED.")
    else:
        pasos.append(f"Solo salida: 8 LED, cada uno con su resistencia de 330 Ω, en {pu['leds_etq']} (pines {pu['leds_rango']}), con los 8 cátodos a una tierra común (GND); el PIC16F628A no tiene otro puerto completo de 8 bits para copiar.")
        pasos.append("Programa: PORTB.output(); PORTB.write(0xA5); PORTB.write(0x0F, 0x3C) debe dejar 0x8D. Comprueba LED por LED.")
    pasos.append(_alimentar("externa"))
    m.pasos = pasos
    m.avisos = ["Los pines de un puerto están repartidos a los dos lados del chip: cada pin va a su propio LED o interruptor (el dibujo los agrupa en un haz).", AVISO]
    return m.guardar(salida)


def t08(salida):
    m, d, p = _m("T08-medidor-pulsos", "887", "T08 · Medidor de pulsos entre dos PIC (#90)", "PIC16F887 mide con CCP1 (RC2) y reporta por UART · alimentado por el adaptador", fuente="modulo")
    m.usb_serie(p["tx"])
    m.externo(p["pwm"], "RB0 (pin 6)", "del PIC16F628A")
    m.pasos = _pasos_base(p) + ["El PIC16F887 es el medidor: captura con CCP1 (RC2, pin 17) y envía por UART (RC6/TX, pin 25) al PC. El mismo firmware medidor para las dos versiones.",
                                "El PIC16F628A es el generador (referencia XC8 o PyxPic): su RB0 (pin 6) va al RC2 del medidor, directo o con un adaptador de nivel si trabajan a tensiones distintas (#90).",
                                "Tierra común entre los dos PIC, el adaptador USB-serie y la pinza del osciloscopio. Prueba el 16F628A primero a 3,3 V y luego a 5 V con los mismos .hex.",
                                "La sonda del DSO3D12 en RB0 del 16F628A da la medida independiente para comparar con lo que reporta el medidor."]
    m.avisos = ["Solo se dibuja el medidor; el generador (PIC16F628A) lleva su montaje de la prueba T01.", AVISO]
    return m.guardar(salida)


def t09(clave, salida):
    pu = PUERTOS[clave] if clave in ("887", "876a") else None
    if clave == "876a":
        leds, etq, rango = list(range(21, 29)), "PORTB", "21-28"
    else:
        leds, etq, rango = pu["leds"], pu["leds_etq"], pu["leds_rango"]
    p0 = PICS[clave]
    m, d, p = _m(f"T09-i2c-{clave}", clave, "T09 · I²C: PCF8574 (#84)", f"SCL en el pin {p0['scl']} y SDA en el pin {p0['sda']} · PCF8574 en 0x20")
    m.i2c(p["scl"], p["sda"], "PCF8574", "0x20")
    m.bus_led(leds, etq, rango)
    m.pasos = _pasos_base(p) + [f"Bus I²C: SCL en el pin {p['scl']} y SDA en el pin {p['sda']}, cada línea con 4,7 kΩ a VDD, hasta el PCF8574 (dirección 0x20: A0, A1 y A2 a GND).",
                                f"PCF8574: P0–P7 con 8 interruptores a GND (su entrada tiene pull-up interno). El PIC copia su lectura a {etq} (pines {rango}) con 8 LED y 330 Ω (como examples/python/i2c/leer_pcf8574.py).",
                                "El PCF8574 se alimenta de VDD y GND y lleva 100 nF cerca. Comprueba las direcciones del escáner y los datos leídos.", _alimentar("externa")]
    m.avisos = [AVISO]
    return m.guardar(salida)


TODOS = (
    [("t01", c) for c in ("887", "876a", "628a", "675")] + [("t02", c) for c in ("887", "876a", "628a", "675")] + [("t03", c) for c in ("887", "876a", "628a")]
    + [("t04", c) for c in ("887", "876a", "628a")] + [("t05", c) for c in ("887", "876a", "628a", "675")] + [("t06", c) for c in ("887", "876a")]
    + [("t07", c) for c in ("887", "876a", "628a")] + [("t08", None)] + [("t09", c) for c in ("887", "876a")]
)


def main(salida=AQUI):
    hechos = []
    for nombre, clave in TODOS:
        f = globals()[nombre]
        hechos.append(f(salida) if clave is None else f(clave, salida))
    for clave in ("pic16f887", "pic16f876a", "pic16f628a", "pic12f675"):
        ruta = pinout.pinout(D.cargar(clave), salida)
        destino = os.path.join(salida, f"02-pinout-{clave}.svg")
        os.replace(ruta, destino)
        hechos.append(destino)
    for h in hechos:
        print(os.path.relpath(h, os.path.join(AQUI, "..", "..")))
    print(len(hechos), "diagramas")


if __name__ == "__main__":
    main(sys.argv[1] if len(sys.argv) > 1 else AQUI)
