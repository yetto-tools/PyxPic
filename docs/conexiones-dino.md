# Conexiones del juego del dinosaurio (PIC16F887)

Vale para `examples/python/i2c/dino.py` y `examples/c/dino.c`: usan los mismos pines. Números de patilla del encapsulado **PDIP-40**
(`devices/pic16f887/pins.json`, DS40001291H p.7).

**Estado:** los dos programas están probados en el simulador de PyxPic; **este montaje completo no se ha probado en hardware**.

## Material

- PIC16F887 (PDIP-40) y fuente de 5 V
- LCD 16x2 HD44780 con mochila I2C PCF8574
- 4 pulsadores
- Resistencias: 10 kΩ (MCLR) y dos de 4,7 kΩ (I2C, si la mochila no las trae)
- Condensadores de 100 nF, uno junto a cada par VDD/VSS

## Tabla de pines

| Pin del PIC | Nombre | Conectar a |
|---|---|---|
| 1 | RE3/MCLR | 10 kΩ a +5 V |
| 11 y 32 | VDD | +5 V |
| 12 y 31 | VSS | GND |
| 18 | RC3/SCL | **SCL** de la mochila (y 4,7 kΩ a +5 V) |
| 23 | RC4/SDA | **SDA** de la mochila (y 4,7 kΩ a +5 V) |
| 33 | RB0 | pulsador **Saltar** → GND |
| 34 | RB1 | pulsador **Agacharse** → GND |
| 35 | RB2 | pulsador **Iniciar / Pausa** → GND |
| 36 | RB3 | pulsador **Menú** → GND |

Mochila I2C: `VCC` a +5 V y `GND` a GND, además de `SCL` y `SDA`.

## Esquema

```
                      +5V
                       |
                     [10k]          +5V      +5V
                       |             |        |
                    +--+---------+  [4k7]   [4k7]
        MCLR   1 ---|            |   |        |        +---------------------+
        VDD 11,32 --| PIC16F887  |   |        |        | Mochila PCF8574     |
        VSS 12,31 --|            |   |        |        | + LCD 16x2          |
        SCL   18 ---|            |---+--------|--------| SCL                 |
        SDA   23 ---|            |------------+--------| SDA                 |
                    |            |               +5V --| VCC                 |
        RB0   33 ---|            |--o/ o-- GND   GND --| GND                 |
        RB1   34 ---|            |--o/ o-- GND         +---------------------+
        RB2   35 ---|            |--o/ o-- GND
        RB3   36 ---|            |--o/ o-- GND
                    +------------+
```

## Notas

- **Pulsadores sin resistencias:** el programa activa las pull-up internas del PORTB; cada botón solo une el pin con GND.
- **Dirección I2C:** el código usa `0x27` (PCF8574; en el bus, `0x4E`). Si tu mochila lleva un PCF8574A es `0x3F`: cambia la constante a `0x7E`
  (`DIRECCION` en Python, `LCD_ADDR` en C). `examples/python/i2c/lcd_buscar.py` la busca.
- **Pantalla encendida pero sin letras:** gira el potenciómetro de contraste de la mochila.
- **MCLR y el K150:** graba con `MCLRE=ON` (ver [programador-k150.md](programador-k150.md)); así la resistencia del pin 1 es necesaria. El de C
  lo pide con `#pragma config`. El de Python **no**: el botón Compilar de VS Code genera el `.hex` con `MCLRE=OFF`. Compílalo con
  `--config MCLRE=ON` (abajo) o pon `config = { MCLRE = "ON" }` en el perfil de un `pyxpic.toml`.
- **RB3 es también PGM:** LVP tiene que estar apagado (lo está en los dos programas) o el botón de menú dará problemas.
- **Reloj:** oscilador interno a 8 MHz; no hace falta cristal.

## Compilar y grabar

```
pyxpic build examples/c/dino.c
pyxpic build examples/python/i2c/dino.py --config MCLRE=ON
```

Con el K150 el PIC se programa en el zócalo del programador y luego se pasa al montaje (ver [programador-k150.md](programador-k150.md)).
En VS Code, el Grabador no debe estar en modo simulador: elige el puerto COM del K150.

## Controles

| Botón | En el título o al perder | Jugando |
|---|---|---|
| RB0 | — | Saltar |
| RB1 | — | Agacharse (esquiva el ave) |
| RB2 | Empezar | Pausa / continuar |
| RB3 | Volver al título | Volver al título (guarda el récord) |

Cactus: hay que saltar. Ave: saltar o agacharse.
