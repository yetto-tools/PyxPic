"""Juego del dinosaurio de Chrome en una pantalla LCD 16x2 por I2C (mochila PCF8574), para el PIC16F887.

Conexion: RC3/SCL y RC4/SDA a la mochila (direccion 0x27; ver lcd_i2c.py). Cuatro pulsadores entre el pin y tierra, con las resistencias de pull-up internas del PORTB:
RB0 = saltar, RB1 = agacharse, RB2 = iniciar/pausa, RB3 = menu. RB3 es tambien PGM: hace falta LVP apagado (el valor por defecto de pyxpic build).
Cactus: hay que saltar. Ave: saltar o agacharse. El record se guarda en las posiciones 0 y 1 de la EEPROM, en BCD.
Timer2 interrumpe cada 10 ms; el bucle principal recupera los avisos pendientes y despues redibuja lo que cambio.

Se escribio para caber en los 80 bytes del banco 0: por eso no hay copia de la pantalla en RAM, el puntaje va en BCD (sin divisiones) y todos
los textos salen de una sola tabla. Hoy el compilador usa los cuatro bancos y solapa locales y temporales, asi que el juego ocupa mucho menos.
Conexiones y esquema: docs/conexiones-dino.md.
Entrada: los cuatro pulsadores.
"""
from pyxpic.device import PIC16F887
from pyxpic.periph.eeprom import EEPROM
from pyxpic.periph.gpio import RB0, RB1, RB2, RB3
from pyxpic.periph.i2c import I2C
from pyxpic.periph.timer import TMR2
from pyxpic.regs import INTCON, OPTION_REG, PORTB, WPUB
from pyxpic.system.time import delay_us, pause

CLOCK: Internal
FREQUENCY: 8MHz

# --- LCD ---
DIRECCION: Const[uint8] = 0x4E     # 0x27 << 1; PCF8574A: 0x7E

# --- botones ---
SALTAR:   Const[uint8] = 0x01      # RB0
AGACHAR:  Const[uint8] = 0x02      # RB1
INICIAR:  Const[uint8] = 0x04      # RB2
MENU:     Const[uint8] = 0x08      # RB3

# --- estados ---
TITULO: Const[uint8] = 0
JUEGO:  Const[uint8] = 1
PAUSA:  Const[uint8] = 2
FIN:    Const[uint8] = 3

# --- caracteres: 1 a 7 son los de la CGRAM ---
DINO:     Const[uint8] = 1         # 1 y 2: los dos cuadros de la carrera
AGACHADO: Const[uint8] = 3
CACTUS:   Const[uint8] = 4
AVE:      Const[uint8] = 5         # 5 y 6: los dos cuadros del vuelo
SUELO:    Const[uint8] = 7

# 8 caracteres de 8 filas (el 0 queda vacio)
FIGURAS: Rom[uint8] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x07, 0x05, 0x07, 0x16, 0x1F, 0x1E, 0x0E, 0x08,     # 1 dinosaurio
    0x07, 0x05, 0x07, 0x16, 0x1F, 0x1E, 0x0E, 0x02,     # 2 dinosaurio
    0x00, 0x00, 0x00, 0x13, 0x1F, 0x1F, 0x0E, 0x0A,     # 3 agachado
    0x04, 0x05, 0x15, 0x15, 0x16, 0x0C, 0x04, 0x04,     # 4 cactus
    0x04, 0x06, 0x0F, 0x1F, 0x00, 0x00, 0x00, 0x00,     # 5 ave, alas arriba
    0x00, 0x00, 0x08, 0x1F, 0x0F, 0x06, 0x04, 0x00,     # 6 ave, alas abajo
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1F,     # 7 suelo
]

# Todos los textos seguidos, cada uno terminado en 0:
#   0 "DINO  REC:"   11 "RB2: Iniciar"   24 "FIN P:"   31 "REC:"   36 " RB2:OK"   44 "PAUSA P:"   53 "RB2: Continuar"   68 "P:"
TEXTOS: Rom[uint8] = [
    68, 73, 78, 79, 32, 32, 82, 69, 67, 58, 0,
    82, 66, 50, 58, 32, 73, 110, 105, 99, 105, 97, 114, 0,
    70, 73, 78, 32, 80, 58, 0,
    82, 69, 67, 58, 0,
    32, 82, 66, 50, 58, 79, 75, 0,
    80, 65, 85, 83, 65, 32, 80, 58, 0,
    82, 66, 50, 58, 32, 67, 111, 110, 116, 105, 110, 117, 97, 114, 0,
    80, 58, 0,
]

ticks: uint8 = 0                   # avisos de 10 ms (lo escribe la interrupcion)
botones: uint8 = 0                 # estado filtrado
pulsados: uint8 = 0                # los que se acaban de pulsar
muestra1: uint8 = 0
muestra2: uint8 = 0

estado: uint8 = 0
puntos_alto: uint8 = 0             # BCD: millares y centenas
puntos_bajo: uint8 = 0             # BCD: decenas y unidades
record_alto: uint8 = 0
record_bajo: uint8 = 0
azar: uint8 = 0xA5                 # LFSR de 8 bits: nunca puede ser 0
salto: uint8 = 0                   # ticks que quedan en el aire
espera: uint8 = 0                  # ticks desde el ultimo avance
velocidad: uint8 = 22              # ticks por avance (menos = mas rapido)
obstaculo: uint8 = 15              # columna
figura: uint8 = 4                  # CACTUS o AVE
cuadro: uint8 = 0                  # animacion (0 o 1)
cambio: bool = False               # hay algo del juego que redibujar
nueva: bool = True                 # cambio el estado: hay que dibujar su pantalla entera


@interrupt
def cada_10ms() -> None:
    global ticks
    if TMR2.expired():
        TMR2.clear()
        ticks += 1


# ---------------------------------------------------------------- LCD

def nibble(v: uint8) -> None:
    # v: los 4 bits en P7..P4, la luz en P3 y RS en P0; E (P2) sube y baja
    I2C.begin()
    I2C.write(DIRECCION)
    I2C.write(v | 0x04)
    I2C.end()
    I2C.begin()
    I2C.write(DIRECCION)
    I2C.write(v)
    I2C.end()


def enviar(b: uint8, rs: uint8) -> None:
    rs |= 0x08                     # luz de fondo encendida
    nibble((b & 0xF0) | rs)
    nibble((b << 4) | rs)
    delay_us(100)


def orden(b: uint8) -> None:
    enviar(b, 0)


def letra(c: uint8) -> None:
    enviar(c, 1)


def borrar() -> None:
    orden(0x01)
    pause(2)


def pantalla_iniciar() -> None:
    pause(200)
    nibble(0x38)                   # arranque a 4 bits (datasheet del HD44780)
    pause(5)
    nibble(0x38)
    delay_us(150)
    nibble(0x38)
    nibble(0x28)
    orden(0x28)                    # 4 bits, 2 lineas
    orden(0x0C)                    # encendida, sin cursor
    orden(0x06)
    orden(0x40)                    # CGRAM
    for i in range(64):
        letra(FIGURAS[i])
    borrar()


def texto(i: uint8) -> None:
    """Escribe desde la posicion i de TEXTOS hasta el 0."""
    c: uint8 = TEXTOS[i]
    while c != 0:
        letra(c)
        i += 1
        c = TEXTOS[i]


def cifras(b: uint8) -> None:
    """Las dos cifras de un byte BCD."""
    enviar((b >> 4) | 0x30, 1)           # sin pasar por letra: ahorra un nivel de pila
    enviar((b & 0x0F) | 0x30, 1)


def ver_puntos() -> None:
    cifras(puntos_alto)
    cifras(puntos_bajo)


def ver_record() -> None:
    cifras(record_alto)
    cifras(record_bajo)


# ---------------------------------------------------------------- pantallas

def pantalla_titulo() -> None:
    borrar()
    texto(0)
    ver_record()
    orden(0xC0)
    texto(11)
    orden(0xCF)
    letra(DINO)


def pantalla_fin() -> None:
    borrar()
    texto(24)
    ver_puntos()
    orden(0xC0)
    texto(31)
    ver_record()
    texto(36)


def pantalla_pausa() -> None:
    borrar()
    texto(44)
    ver_puntos()
    orden(0xC0)
    texto(53)


def pantalla_juego() -> None:
    global cambio
    borrar()
    orden(0x8A)
    texto(68)
    orden(0xC0)
    for i in range(16):
        letra(SUELO)
    cambio = True


def pantalla() -> None:
    """La pantalla completa del estado actual. Se llama desde main para no agotar la pila de 8 niveles."""
    if estado == TITULO:
        pantalla_titulo()
    elif estado == JUEGO:
        pantalla_juego()
    elif estado == PAUSA:
        pantalla_pausa()
    else:
        pantalla_fin()


def dibujar() -> None:
    """Dinosaurio, obstaculo y puntos: el LCD no se borra durante el juego."""
    global cambio
    cambio = False
    orden(0x82)                    # fila de arriba, columna del dinosaurio
    if salto != 0:
        letra(DINO + cuadro)
        orden(0xC2)
        letra(SUELO)
    else:
        letra(32)
        orden(0xC2)
        if botones & AGACHAR != 0:
            letra(AGACHADO)
        else:
            letra(DINO + cuadro)
    if obstaculo != 15:            # borra la columna que dejo libre
        orden(0xC1 + obstaculo)
        if obstaculo != 1 or salto != 0:
            letra(SUELO)
    else:
        orden(0xC0)
        letra(SUELO)
    if obstaculo != 2 or salto != 0:
        orden(0xC0 + obstaculo)
        if figura == AVE:
            letra(AVE + cuadro)
        else:
            letra(CACTUS)
    orden(0x8C)
    ver_puntos()


# ---------------------------------------------------------------- record

def cargar_record() -> None:
    global record_alto, record_bajo
    record_bajo = EEPROM.read(0)
    record_alto = EEPROM.read(1)
    if record_alto == 0xFF:        # EEPROM virgen
        record_alto = 0
        record_bajo = 0


def guardar_record() -> None:
    global record_alto, record_bajo
    if puntos_alto < record_alto:
        return
    if puntos_alto == record_alto and puntos_bajo <= record_bajo:
        return
    record_alto = puntos_alto
    record_bajo = puntos_bajo
    EEPROM.write(0, record_bajo)
    EEPROM.write(1, record_alto)


# ---------------------------------------------------------------- juego

def leer_botones() -> None:
    """Antirrebote: un boton cambia cuando 3 muestras seguidas (30 ms) coinciden."""
    global botones, pulsados, muestra1, muestra2
    crudo: uint8 = ~PORTB.read() & 0x0F
    pulsados = ~botones                                   # los que estaban sueltos
    botones &= crudo | muestra1 | muestra2                # se suelta con 3 ceros
    botones |= crudo & muestra1 & muestra2                # se pulsa con 3 unos
    pulsados &= botones
    muestra2 = muestra1
    muestra1 = crudo


def sortear() -> None:
    global azar
    bit: uint8 = azar & 1
    azar >>= 1
    if bit != 0:
        azar ^= 0xB8


def sumar_punto() -> None:
    global puntos_alto, puntos_bajo, velocidad
    if puntos_bajo == 0x99:
        if puntos_alto == 0x99:
            return
        puntos_bajo = 0
        puntos_alto += 1
        if puntos_alto & 0x0F == 10:
            puntos_alto += 6
    else:
        puntos_bajo += 1
        if puntos_bajo & 0x0F == 10:
            puntos_bajo += 6
    if velocidad > 9:                                     # cada 5 puntos, mas rapido
        if puntos_bajo & 0x0F == 0 or puntos_bajo & 0x0F == 5:
            velocidad -= 1


def empezar() -> None:
    global puntos_alto, puntos_bajo, salto, espera, velocidad, obstaculo, figura, estado
    puntos_alto = 0
    puntos_bajo = 0
    salto = 0
    espera = 0
    velocidad = 22
    obstaculo = 15
    figura = CACTUS
    estado = JUEGO


def avanzar() -> None:
    global obstaculo, figura, cuadro, cambio
    cuadro ^= 1
    cambio = True
    if obstaculo == 0:
        obstaculo = 15
        sortear()
        figura = CACTUS + (azar & 1)                      # CACTUS o AVE
    else:
        obstaculo -= 1
    if obstaculo == 1:                                    # ya paso: un punto
        sumar_punto()


def correr() -> None:
    """10 ms de juego."""
    global estado, salto, espera, cambio, nueva
    if salto != 0:
        salto -= 1
        if salto == 0:
            cambio = True
    if pulsados & SALTAR != 0 and salto == 0:
        salto = 45
        cambio = True
    if pulsados & AGACHAR != 0:
        cambio = True
    espera += 1
    if espera >= velocidad:
        espera = 0
        avanzar()
    if obstaculo == 2 and salto == 0:
        if figura == CACTUS or botones & AGACHAR == 0:
            estado = FIN
            guardar_record()
            nueva = True


def paso() -> None:
    global estado, nueva
    leer_botones()
    if pulsados & MENU != 0:
        if estado == JUEGO or estado == PAUSA:
            guardar_record()
        estado = TITULO
        nueva = True
    elif estado == TITULO or estado == FIN:
        sortear()                                         # la semilla depende de cuando se pulsa
        if pulsados & INICIAR != 0:
            empezar()
            nueva = True
    elif pulsados & INICIAR != 0:
        if estado == JUEGO:
            estado = PAUSA
        else:
            estado = JUEGO
        nueva = True
    elif estado == JUEGO:
        correr()


# ---------------------------------------------------------------- arranque

@init_device
def configurar() -> None:
    RB0.input()
    RB1.input()
    RB2.input()
    RB3.input()
    WPUB.write(0x0F)
    OPTION_REG.RBPU.clear()        # pull-ups del PORTB


def main() -> None:
    global nueva
    visto: uint8 = 0
    I2C.start(freq=100000)
    pantalla_iniciar()
    cargar_record()
    TMR2.every_ms(10)
    TMR2.interrupt_on()
    INTCON.GIE.set()
    visto = ticks
    while True:
        while visto != ticks:
            visto += 1
            paso()
        if nueva:
            nueva = False
            pantalla()
        if cambio and estado == JUEGO:
            dibujar()
