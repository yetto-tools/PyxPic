// PIC: 16F887
// Juego del dinosaurio de Chrome en una LCD 16x2 por I2C (mochila PCF8574 en 0x27), escrito en C.
// Conexiones y esquema: docs/conexiones-dino.md.
// RC3/SCL y RC4/SDA a la mochila; pulsadores a tierra: RB0 saltar, RB1 agacharse, RB2 iniciar/pausa, RB3 menu.
// Compila con PyxPic (pyxpic build examples/c/dino.c) y tambien con XC8. La version en Python es examples/python/i2c/dino.py.
#include <xc.h>

#pragma config FOSC = INTRC_NOCLKOUT, WDTE = OFF, PWRTE = ON, MCLRE = ON, CP = OFF, CPD = OFF
#pragma config BOREN = OFF, IESO = OFF, FCMEN = OFF, LVP = OFF    // LVP apagado: RB3 es un boton
#pragma config BOR4V = BOR40V, WRT = OFF
#define _XTAL_FREQ 8000000

#define LCD_ADDR  0x4E          // 0x27 << 1
#define RS        0x01
#define E_BIT     0x04
#define LUZ       0x08

#define JUMP      0x01
#define DUCK      0x02
#define START     0x04
#define MENU      0x08

#define TITLE     0
#define PLAY      1
#define PAUSE     2
#define OVER      3

#define DINO      1
#define DINO2     2
#define CROUCH    3
#define CACTUS    4
#define BIRD      5
#define BIRD2     6
#define GROUND    7
#define EMPTY     32

#define PLAYER    2
#define MAX_SCORE 9999

static const uint8_t figuras[56] = {
    0x07, 0x05, 0x07, 0x16, 0x1F, 0x1E, 0x0E, 0x08,
    0x07, 0x05, 0x07, 0x16, 0x1F, 0x1E, 0x0E, 0x02,
    0x00, 0x00, 0x00, 0x13, 0x1F, 0x1F, 0x0E, 0x0A,
    0x04, 0x05, 0x15, 0x15, 0x16, 0x0C, 0x04, 0x04,
    0x04, 0x06, 0x0F, 0x1F, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x08, 0x1F, 0x0F, 0x06, 0x04, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1F
};

static uint8_t frame[32], previous[32];
static uint8_t debounce[4];
static volatile uint8_t ticks;
static uint8_t buttons, pressed, state;
static uint8_t jump_time, move_time, speed, obstacle, bird, animation;
static uint16_t score, record, rng = 0xACE1;

// ---------------------------------------------------------------- I2C y LCD

static void i2c_wait(void) { while ((SSPCON2 & 0x1F) || (SSPSTAT & 0x04)) {} }

static void i2c_init(void) {
    TRISC3 = 1; TRISC4 = 1;
    SSPADD = 19;                 // 100 kHz a 8 MHz
    SSPSTAT = 0x80;
    SSPCON = 0x28;               // maestro I2C
    SSPCON2 = 0;
}

static void i2c_write_lcd(uint8_t d) {
    i2c_wait(); SSPCON2bits.SEN = 1;
    i2c_wait(); SSPBUF = LCD_ADDR;
    i2c_wait(); SSPBUF = d;
    i2c_wait(); SSPCON2bits.PEN = 1;
}

static void lcd_nibble(uint8_t v) {
    i2c_write_lcd(v | E_BIT);
    i2c_write_lcd(v);
}

static void lcd_send(uint8_t b, uint8_t rs) {
    lcd_nibble((b & 0xF0) | rs | LUZ);
    lcd_nibble((uint8_t)(b << 4) | rs | LUZ);
    __delay_us(100);
}

static void lcd_cmd(uint8_t c) { lcd_send(c, 0); }

static void lcd_init(void) {
    uint8_t i;
    __delay_ms(200);
    lcd_nibble(0x38); __delay_ms(5);
    lcd_nibble(0x38); __delay_us(150);
    lcd_nibble(0x38);
    lcd_nibble(0x28);
    lcd_cmd(0x28); lcd_cmd(0x0C); lcd_cmd(0x06);
    lcd_cmd(0x40);                              // CGRAM: el caracter 0 queda vacio
    for (i = 0; i < 8; i++) lcd_send(0, RS);
    for (i = 0; i < 56; i++) lcd_send(figuras[i], RS);
    lcd_cmd(0x01); __delay_ms(2);
}

// ---------------------------------------------------------------- EEPROM

static uint8_t ee_read(uint8_t addr) {
    EEADR = addr;
    EECON1bits.EEPGD = 0;
    EECON1bits.RD = 1;
    return EEDAT;
}

static void ee_write(uint8_t addr, uint8_t value) {
    uint8_t gie;
    if (ee_read(addr) == value) return;
    EEADR = addr; EEDAT = value; EECON1bits.EEPGD = 0;
    EECON1bits.WREN = 1;
    gie = INTCONbits.GIE; INTCONbits.GIE = 0;
    EECON2 = 0x55; EECON2 = 0xAA; EECON1bits.WR = 1;
    INTCONbits.GIE = gie;
    while (EECON1bits.WR) {}
    EECON1bits.WREN = 0;
}

static void load_record(void) {
    record = (uint16_t)ee_read(0) | ((uint16_t)ee_read(1) << 8);
    if (record > MAX_SCORE) record = 0;
}

static void save_record(void) {
    if (score > record) {
        record = score;
        ee_write(0, (uint8_t)record);
        ee_write(1, (uint8_t)(record >> 8));
    }
}

// ---------------------------------------------------------------- tiempo y botones

// Timer2: 8 MHz/4, prescaler 16, PR2 = 124, postscaler 10: 10 ms.
void __interrupt() isr(void) {
    if (PIE1bits.TMR2IE && PIR1bits.TMR2IF) {
        PIR1bits.TMR2IF = 0;
        ticks++;
    }
}

static void timer_init(void) {
    T2CON = 0; TMR2 = 0; PR2 = 124;
    PIR1bits.TMR2IF = 0; PIE1bits.TMR2IE = 1;
    INTCONbits.PEIE = 1; INTCONbits.GIE = 1;
    T2CON = 0x4E;
}

// Antirrebote: 3 muestras seguidas (30 ms).
static void read_buttons(void) {
    uint8_t raw = (uint8_t)(~PORTB) & 0x0F, i, mask;
    pressed = 0;
    for (i = 0; i < 4; i++) {
        mask = (uint8_t)(1u << i);
        if ((raw & mask) == (buttons & mask)) debounce[i] = 0;
        else if (++debounce[i] >= 3) {
            debounce[i] = 0;
            buttons ^= mask;
            if (buttons & mask) pressed |= mask;
        }
    }
}

// ---------------------------------------------------------------- juego

static uint16_t random_next(void) {
    rng = (rng >> 1) ^ ((rng & 1u) ? 0xB400u : 0u);
    return rng;
}

static void start_game(void) {
    score = 0; jump_time = 0; move_time = 0; speed = 22;
    obstacle = 15; bird = 0; animation = 0; state = PLAY;
}

static void game_tick(void) {
    read_buttons();
    if (pressed & MENU) {
        if (state == PLAY || state == PAUSE) save_record();
        state = TITLE;
        return;
    }
    if (state == TITLE || state == OVER) {
        random_next();
        if (pressed & START) start_game();
        return;
    }
    if (pressed & START) { state = (state == PLAY) ? PAUSE : PLAY; return; }
    if (state != PLAY) return;
    if (jump_time) jump_time--;
    if ((pressed & JUMP) && !jump_time) jump_time = 45;
    if (++move_time >= speed) {
        move_time = 0; animation ^= 1;
        if (obstacle == 0) {
            obstacle = 15; bird = (uint8_t)(random_next() & 1u);
        } else obstacle--;
        if (obstacle == PLAYER - 1) {
            if (score < MAX_SCORE) score++;
            if (score && (score % 5u) == 0 && speed > 9) speed--;
        }
    }
    // Cactus: saltar. Ave baja: saltar o agacharse.
    if (obstacle == PLAYER && !jump_time && !(bird && (buttons & DUCK))) {
        state = OVER; save_record();
    }
}

// ---------------------------------------------------------------- dibujo

static void text_at(uint8_t p, const char *s) {
    while (*s && p < 32) frame[p++] = (uint8_t)*s++;
}

static void number_at(uint8_t p, uint16_t n) {
    uint8_t i;
    for (i = 4; i > 0; i--) {
        frame[p + i - 1] = (uint8_t)('0' + n % 10u);
        n /= 10u;
    }
}

// Actualiza solo las celdas que cambiaron: no borra el LCD durante el juego.
static void render(void) {
    uint8_t i, pos;
    for (i = 0; i < 32; i++) frame[i] = EMPTY;
    if (state == TITLE) {
        text_at(0, "DINO  REC:"); number_at(10, record);
        text_at(16, "RB2: Iniciar"); frame[31] = DINO;
    } else if (state == OVER) {
        text_at(0, "FIN P:"); number_at(6, score);
        text_at(16, "REC:"); number_at(20, record); text_at(25, "RB2:OK");
    } else if (state == PAUSE) {
        text_at(0, "PAUSA P:"); number_at(8, score);
        text_at(16, "RB2: Continuar");
    } else {
        text_at(10, "P:"); number_at(12, score);
        for (i = 16; i < 32; i++) frame[i] = GROUND;
        frame[16 + obstacle] = bird ? (animation ? BIRD : BIRD2) : CACTUS;
        pos = jump_time ? PLAYER : 16 + PLAYER;
        frame[pos] = (!jump_time && (buttons & DUCK)) ? CROUCH : (animation ? DINO : DINO2);
    }
    for (i = 0; i < 32; i++) {
        if (frame[i] != previous[i]) {
            lcd_cmd((uint8_t)(0x80 | ((i < 16) ? i : (0x40 + i - 16))));
            lcd_send(frame[i], RS);
            previous[i] = frame[i];
        }
    }
}

void main(void) {
    uint8_t last;
    OSCCON = 0x71; __delay_ms(10);
    ANSEL = 0; ANSELH = 0;
    TRISB |= 0x0F; WPUB = 0x0F; OPTION_REGbits.nRBPU = 0;
    i2c_init(); lcd_init(); load_record();
    state = TITLE; render(); timer_init(); last = ticks;
    for (;;) {
        if (last != ticks) {
            do { last++; game_tick(); } while (last != ticks);
            render();
        }
    }
}
