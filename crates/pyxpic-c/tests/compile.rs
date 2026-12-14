//! C compilado de punta a punta (etapa 2). La prueba principal compara con XC8: el mismo `.c`, compilado por los dos y ejecutado en el
//! simulador, tiene que emitir los mismos bytes. Cada programa dice ademas los valores esperados, asi que sin XC8 tambien se comprueba.
//! XC8: `PYXPIC_TEST_XC8_CC` (ruta de `xc8-cc`) y `PYXPIC_TEST_XC8_DFP` (carpeta `xc8` del DFP).

use std::path::PathBuf;
use std::process::Command;

use pyxpic_c::{compile, Options};
use pyxpic_device::DevicePack;
use pyxpic_pic14::sim::Sim;
use pyxpic_pic14::Image;

fn pack() -> DevicePack {
    DevicePack::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887")).unwrap()
}

fn options() -> Options {
    let p = pack();
    Options { device: Some(p.device.name.clone()), device_headers: p.c_headers.clone(), eeprom_bytes: p.memory.eeprom.bytes, program_words: p.memory.program.words, ..Options::default() }
}

/// `OUT(v)` emite un byte; `OUT16`/`OUT32` el byte bajo primero; `FIN()` marca el final.
const PRELUDE: &str = r#"
#include <xc.h>
#pragma config FOSC = INTRC_NOCLKOUT, WDTE = OFF, PWRTE = OFF, MCLRE = ON, LVP = OFF, BOREN = OFF
#define _XTAL_FREQ 4000000
#define OUT(v) do { PORTD = (uint8_t)(v); PORTCbits.RC0 = !PORTCbits.RC0; } while (0)
#define OUT16(v) do { uint16_t o16 = (uint16_t)(v); OUT(o16); OUT(o16 >> 8); } while (0)
#define OUT32(v) do { uint32_t o32 = (uint32_t)(v); OUT16(o32); OUT16(o32 >> 16); } while (0)
#define INIT() do { ANSEL = 0; ANSELH = 0; TRISB = 0; TRISC = 0; TRISD = 0; PORTB = 0; PORTC = 0; PORTD = 0; } while (0)
#define FIN() do { PORTBbits.RB0 = 1; while (1) {} } while (0)
"#;

/// (nombre, programa, bytes esperados)
const PROGRAMS: &[(&str, &str, &[u8])] = &[
    (
        "variables absolutas y __eeprom",
        r#"
__EEPROM_DATA(0x10, 0x20, 0x30, 0x40, 0x50, 0x60, 0x70, 0x80);
__eeprom unsigned char tag[3] = { 0xA1, 0xA2, 0xA3 };
__eeprom unsigned int counter = 0x1234;
__eeprom long big = 0x01020304L;
uint8_t ab __at(0x30);
uint16_t wide __at(0x34);
uint8_t arr[4] __at(0x40);
void absolutas(void) {
    ab = 5; wide = 0x0A0B; arr[2] = 9;
    OUT(*(volatile uint8_t *)0x30); OUT(*(volatile uint8_t *)0x34); OUT(*(volatile uint8_t *)0x35); OUT(*(volatile uint8_t *)0x42);  // 5 B A 9
}
void leer(void) {
    OUT(eeprom_read(0)); OUT(eeprom_read(7));                                  // 10 80
    OUT(tag[0]); OUT(tag[2]); OUT(counter); OUT(counter >> 8);                 // A1 A3 34 12
    OUT(big); OUT(big >> 24);                                                  // 4 1
}
void escribir(void) {
    counter += 1; tag[1] = 0x55; big = 0x0A0B0C0DL;
}
void releer(void) {
    OUT(counter); OUT(tag[1]); OUT(tag[0]); OUT(eeprom_read(13)); OUT(eeprom_read(16)); OUT(big >> 16); // 35 55 A1 y lo que XC8 deja en 13 y 16 (big, tag, counter por tamano): 55 12; 0B
}
void main(void) {
    INIT();
    absolutas(); leer(); escribir(); releer();
    FIN();
}
"#,
        &[5, 0x0B, 0x0A, 9, 0x10, 0x80, 0xA1, 0xA3, 0x34, 0x12, 4, 1, 0x35, 0x55, 0xA1, 0x55, 0x12, 0x0B],
    ),
    (
        "punteros a funcion",
        r#"
typedef uint8_t (*op_t)(uint8_t);
typedef void (*cb_t)(uint8_t);
uint8_t dbl(uint8_t x) { return x * 2; }
uint8_t inc(uint8_t x) { return x + 1; }
uint8_t neg(uint8_t x) { return (uint8_t)-x; }
op_t table[3] = { dbl, inc, neg };
struct Handler { cb_t cb; uint8_t arg; };
volatile uint8_t sink;
void store(uint8_t v) { sink = v; }
void twice(uint8_t v) { sink = v + v; }
struct Handler h = { store, 7 };
uint8_t apply(op_t f, uint8_t v) { if (f) return f(v); return 99; }
op_t chosen = inc;
void main(void) {
    INIT();
    OUT(table[0](5)); OUT(table[1](5)); OUT(table[2](1));  // 10 6 255
    OUT(apply(dbl, 8)); OUT(apply(0, 8));                  // 16 99
    OUT(chosen(1));                                        // 2
    chosen = dbl; OUT(chosen(1)); OUT((*chosen)(4));       // 2 8
    h.cb(h.arg); OUT(sink);                                // 7
    h.cb = twice; h.cb(21); OUT(sink);                     // 42
    op_t p = &neg; OUT(p == neg); OUT(p == inc);           // 1 0
    for (uint8_t i = 0; i < 3; i++) OUT(table[i](10));     // 20 11 246
    FIN();
}
"#,
        &[10, 6, 255, 16, 99, 2, 2, 8, 7, 42, 1, 0, 20, 11, 246],
    ),
    (
        "struct, union, campos de bits y ->",
        r#"
struct P { uint8_t x; uint8_t y; };
typedef struct { uint8_t a; uint16_t b; int8_t c; } T;
struct N { uint8_t v; struct N *next; };
struct F { unsigned a:1; unsigned b:3; unsigned c:4; };
union U { uint16_t w; uint8_t b[2]; };
struct Q { uint8_t id; char name[4]; uint16_t vals[2]; };
struct P pa = {7, 8};
T t = {1, 0x1234, -2};
struct N n1, n2, n3;
struct F f;
union U u;
struct P arr[3];
struct Q q;
void clr(struct P *p) { p->x = 0; p->y = 0; }
uint8_t sumn(struct N *p) { uint8_t s = 0; while (p) { s += p->v; p = p->next; } return s; }
void main(void) {
    INIT();
    OUT(pa.x); OUT(pa.y);                                   // 7 8
    OUT16(t.b); OUT(t.a); OUT(t.c);                         // 34 12 1 254
    t.b += 0x0101; OUT16(t.b);                              // 35 13
    n1.v = 1; n2.v = 2; n3.v = 3; n1.next = &n2; n2.next = &n3; n3.next = 0;
    OUT(sumn(&n1));                                         // 6
    OUT(n1.next->next->v);                                  // 3
    f.a = 1; f.b = 5; f.c = 9; OUT(f.a); OUT(f.b); OUT(f.c); // 1 5 9
    f.b = 2; OUT(f.a); OUT(f.b); OUT(f.c);                  // 1 2 9
    u.w = 0x1234; OUT(u.b[0]); OUT(u.b[1]);                 // 34 12
    for (uint8_t i = 0; i < 3; i++) { arr[i].x = i; arr[i].y = i * 2 + 1; }
    OUT(arr[2].x); OUT(arr[1].y);                           // 2 3
    struct P *pp = &arr[1]; pp->y = 50; OUT(arr[1].y); pp++; OUT(pp->x); // 50 2
    clr(&pa); OUT(pa.x + pa.y);                             // 0
    struct P loc = {4, 5}; pa = loc; OUT(pa.y);             // 5
    OUT(sizeof(struct P)); OUT(sizeof(T));                  // 2 4
    q.id = 9; q.name[0] = 'h'; q.name[3] = 'i'; q.vals[1] = 0xBEEF;
    OUT(q.name[3]); OUT16(q.vals[1]); OUT(sizeof(q));       // 105 EF BE 9
    struct Q *qp = &q; qp->vals[0] = 0x0102; OUT16(q.vals[0]); OUT(qp->name[0]); // 02 01 104
    FIN();
}
"#,
        &[7, 8, 0x34, 0x12, 1, 254, 0x35, 0x13, 6, 3, 1, 5, 9, 1, 2, 9, 0x34, 0x12, 2, 3, 50, 2, 0, 5, 2, 4, 105, 0xEF, 0xBE, 9, 0x02, 0x01, 104],
    ),
    (
        "punteros a RAM",
        r#"
uint8_t buf[8];
uint8_t a0[60], a1[60], a2[60], a3[60];
uint16_t gw;
void put(uint8_t *p, uint8_t v) { *p = v; }
void swap(uint8_t *a, uint8_t *b) { uint8_t t = *a; *a = *b; *b = t; }
uint8_t sum(uint8_t *p, uint8_t n) { uint8_t s = 0; while (n--) s += *p++; return s; }
void set16(uint16_t *p, uint16_t v) { *p = v; }
void fill(uint8_t *p, uint8_t v) { p[59] = v; }
void main(void) {
    INIT();
    for (uint8_t i = 0; i < 8; i++) buf[i] = i * 3;
    OUT(sum(buf, 8));                                       // 84
    put(&buf[2], 99); OUT(buf[2]);                          // 99
    uint8_t x = 5, y = 9; swap(&x, &y); OUT(x); OUT(y);     // 9 5
    uint8_t *p = buf + 3; OUT(*p); OUT(p[2]); OUT(*(p + 1)); // 9 15 12
    OUT(p - buf);                                           // 3
    p--; OUT(*p--); OUT(*p);                                // 99 3
    set16(&gw, 0x1234); OUT16(gw);                          // 34 12
    uint16_t loc = 0; set16(&loc, 0xABCD); OUT16(loc);      // CD AB
    p = 0; OUT(p == 0); OUT(p != buf);                      // 1 1
    fill(a0, 1); fill(a1, 2); fill(a2, 3); fill(a3, 4);
    OUT(a0[59]); OUT(a1[59]); OUT(a2[59]); OUT(a3[59]);     // 1 2 3 4
    *(a3 + 10) = 77; OUT(a3[10]);                           // 77
    FIN();
}
"#,
        &[84, 99, 9, 5, 9, 15, 12, 3, 99, 3, 0x34, 0x12, 0xCD, 0xAB, 1, 1, 1, 2, 3, 4, 77],
    ),
    (
        "goto, asm y EEPROM",
        r#"
volatile uint8_t k = 0;
void main(void) {
    INIT();
    uint8_t n = 0;
otra:
    n++;
    if (n < 5) goto otra;
    OUT(n);                                                 // 5
    asm("nop");
    asm("clrwdt");
    eeprom_write(3, 0x5A);
    eeprom_write(4, n + 1);
    OUT(eeprom_read(3)); OUT(eeprom_read(4));              // 0x5A 6
    if (k) goto fuera;
    OUT(7);
fuera:
    OUT(8);
    FIN();
}
"#,
        &[5, 0x5A, 6, 7, 8],
    ),
    (
        "promociones y truncado",
        r#"
volatile uint8_t a = 200, b = 100;
volatile int8_t s = -5;
void main(void) {
    INIT();
    uint16_t w = a + b;          OUT16(w);                 // 300: la suma es int
    uint8_t t = a + b;           OUT(t);                   // 44
    OUT((a + b) > 255);                                     // 1
    OUT((a + b) / 2);                                       // 150
    OUT(a * b / 100);                                       // 20000 / 100 = 200
    OUT(s < 0); OUT((uint8_t)s > 0); OUT(s);                // 1 1 251
    OUT16(s * 3);                                           // -15
    OUT16(-a);                                              // -200
    OUT16(~b);                                              // ~100 como int
    OUT((uint8_t)(b - a) == 156);                           // 1
    OUT((b - a) < 0);                                       // 1: la resta es int
    OUT16((uint16_t)b - 101);                               // 65535
    OUT(sizeof(int)); OUT(sizeof(uint32_t)); OUT(sizeof(a));
    FIN();
}
"#,
        &[44, 1, 44, 1, 150, 200, 1, 1, 251, 0xF1, 0xFF, 0x38, 0xFF, 0x9B, 0xFF, 1, 1, 0xFF, 0xFF, 2, 4, 1],
    ),
    (
        "16 y 32 bits, division con signo y desplazamientos",
        r#"
volatile uint16_t u = 50000;
volatile int16_t n = -1234;
volatile uint32_t big = 100000UL;
volatile uint8_t k = 3;
void main(void) {
    INIT();
    OUT16(u / 7); OUT16(u % 7);
    OUT16(n / 10); OUT16(n % 10);
    OUT16(n >> 2); OUT16(u >> k); OUT16(u << 1); OUT16(1u << k);
    FIN();
}
"#,
        &[0xE6, 0x1B, 6, 0, 0x85, 0xFF, 0xFC, 0xFF, 0xCB, 0xFE, 0x6A, 0x18, 0xA0, 0x86, 8, 0],
    ),
    (
        "32 bits",
        r#"
volatile uint16_t u = 50000;
volatile int16_t n = -1234;
volatile uint32_t big = 100000UL;
volatile uint8_t k = 3;
uint32_t r;
static void emite(void) { OUT(r); OUT(r >> 8); OUT(r >> 16); OUT(r >> 24); }
static void uno(void) { r = big * 3; emite(); r = big - 100001UL; emite(); }
static void dos(void) { r = big / k; emite(); OUT(big > 65535); OUT(n < u ? 1 : 0); }
static void tres(void) { r = n; r *= 1000; emite(); }
void main(void) {
    INIT();
    uno(); dos(); tres();
    FIN();
}
"#,
        &[0xE0, 0x93, 4, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0x35, 0x82, 0, 0, 1, 0, 0xB0, 0x2B, 0xED, 0xFF],
    ),
    (
        "el resultado se calcula con el tipo de C aunque el destino sea mas ancho",
        r#"
volatile uint16_t a = 50000, b = 40000;
volatile uint8_t c = 200;
uint32_t r;
static void emite(void) { OUT(r); OUT(r >> 8); OUT(r >> 16); OUT(r >> 24); }
static void uno(void) { r = a + b; emite(); r = a << 2; emite(); }
static void dos(void) { r = ~c; emite(); r = (uint32_t)a + b; emite(); }
void main(void) {
    INIT();
    uno(); dos();
    FIN();
}
"#,
        &[0x90, 0x5F, 0, 0, 0x40, 0x0D, 0, 0, 0x37, 0xFF, 0xFF, 0xFF, 0x90, 0x5F, 1, 0],
    ),
    (
        "control de flujo",
        r#"
enum { ROJO, VERDE = 5, AZUL };
uint8_t marca(uint8_t v) { OUT(v); return v; }
void main(void) {
    INIT();
    uint8_t total = 0;
    for (uint8_t i = 0; i < 20; i++) {
        if (i == 3) continue;
        if (i == 8) break;
        total += i;
    }
    OUT(total);
    uint8_t j = 0;
    do { j += 2; } while (j < 7);
    OUT(j);
    for (uint8_t c = 0; c < 8; ++c) {
        switch (c) {
            case 0: OUT(10); break;
            case 1:
            case 2: OUT(20);
            case 3: OUT(30); break;
            case VERDE: OUT(50); break;
            case AZUL: continue;
            default: OUT(99);
        }
        OUT(c);
    }
    if (marca(0) && marca(1)) OUT(111); else OUT(112);
    if (marca(1) || marca(2)) OUT(113);
    OUT(marca(7) > 3 ? marca(8) : marca(9));
    uint8_t x = (marca(1), marca(2), 40);
    OUT(x);
    OUT(VERDE + AZUL);
    FIN();
}
"#,
        &[25, 8, 10, 0, 20, 30, 1, 20, 30, 2, 30, 3, 99, 4, 50, 5, 99, 7, 0, 112, 1, 113, 7, 8, 8, 1, 2, 40, 11],
    ),
    (
        "arreglos, tablas, cadenas y asignaciones compuestas",
        r#"
const char texto[] = "PIC";
const uint8_t tabla[5] = {2, 3, 5, 7, 11};
uint8_t buf[6] = {1, 2};
volatile uint8_t i = 3;
uint16_t acumulado = 1000;
void main(void) {
    INIT();
    OUT(sizeof(texto)); OUT(texto[0]); OUT(texto[i]);
    for (uint8_t n = 0; n < sizeof(tabla); n++) buf[n] += tabla[n];
    for (uint8_t n = 0; n < 6; n++) OUT(buf[n]);
    buf[i]++; OUT(buf[3]);
    OUT(buf[i]++); OUT(++buf[i]); OUT(buf[i]--); OUT(--buf[i]);
    uint8_t v = 10;
    v += 7; v -= 2; v *= 3; OUT(v); v /= 4; v %= 7; OUT(v);
    v <<= 5; OUT(v); v >>= 3; OUT(v); v |= 0x81; v &= 0xF3; v ^= 0xFF; OUT(v);
    uint8_t y = v++; OUT(y); OUT(v); y = ++v; OUT(y); OUT(v);
    acumulado += tabla[i] * 100; OUT16(acumulado);
    acumulado = acumulado + 60000u; OUT16(acumulado);
    FIN();
}
"#,
        &[4, 80, 0, 3, 5, 5, 7, 11, 0, 8, 8, 10, 10, 8, 45, 4, 128, 16, 0x6E, 0x6E, 0x6F, 0x70, 0x70, 0xA4, 0x06, 0x04, 0xF1],
    ),
    (
        "funciones, static y recursos del chip",
        r#"
static uint8_t cuenta(void) { static uint8_t n = 5; return n++; }
static uint16_t potencia(uint8_t base, uint8_t exp) { uint16_t r = 1; while (exp--) r *= base; return r; }
static int16_t resta(int16_t a, int16_t b) { return a - b; }
static void espera(void);
uint8_t g;
void main(void) {
    INIT();
    OUT(cuenta()); OUT(cuenta()); OUT(cuenta());
    OUT16(potencia(3, 7));
    OUT16(resta(resta(10, 20), resta(100, 1)));
    OUT(g);
    OSCCONbits.IRCF = 6; OUT(OSCCONbits.IRCF); OUT(OSCCON & 0x70);
    OSCCONbits.IRCF = i_de(2); OUT(OSCCONbits.IRCF);
    TRISBbits.TRISB3 = 1; OUT(TRISB); TRISB3 = 0; OUT(TRISB);
    PORTBbits.RB1 = 1; RB2 = 1; PORTBbits.RB1 ^= 1; OUT(PORTB);
    uint8_t bit = 2; RB4 = bit; OUT(PORTB); RB4 = bit + 1; OUT(PORTB);
    CCPR1 = 0x1234; OUT(CCPR1L); OUT(CCPR1H); OUT16(CCPR1);
    __nop(); CLRWDT(); espera(); OUT(1);
    FIN();
}
static void espera(void) { __delay_us(50); __delay_ms(2); }
"#,
        &[5, 6, 7, 0x8B, 0x08, 0x93, 0xFF, 0, 6, 0x60, 2, 8, 0, 4, 4, 0x14, 0x34, 0x12, 0x34, 0x12, 1],
    ),
    (
        "stdarg: funciones con ... leen sus argumentos de mas",
        r#"
#include <stdarg.h>
static int sum(uint8_t n, ...) {
    va_list ap;
    int total = 0;
    va_start(ap, n);
    while (n--) total += va_arg(ap, int);
    va_end(ap);
    return total;
}
static long lsum(uint8_t n, ...) {
    va_list ap;
    long total = 0;
    va_start(ap, n);
    while (n--) total += va_arg(ap, long);
    va_end(ap);
    return total;
}
static uint8_t char_at(uint8_t n, ...) {
    va_list ap;
    va_start(ap, n);
    char *s = va_arg(ap, char *);
    return s[n];
}
char word[4] = "abc";
void main(void) {
    INIT();
    uint8_t c = 7;
    OUT16(sum(3, 10, 20, 30));
    OUT16(sum(2, 1000, -1));
    OUT32(lsum(2, 100000L, 5L));
    OUT16(sum(2, c, 'A'));
    OUT16(sum(0));
    OUT(char_at(1, word));
    OUT16(sum(2, sum(2, 1, 2), sum(1, 40)));
    FIN();
}
"#,
        &[60, 0, 0xE7, 0x03, 0xA5, 0x86, 0x01, 0x00, 72, 0, 0, 0, b'b', 43, 0],
    ),

    (
        "inicializadores designados",
        r#"
struct S { uint8_t a; uint16_t b; uint8_t c[2]; };
struct S s = { .c = {7, 8}, .a = 1 };
struct S t = { .b = 0x1234, 3 };
uint8_t arr[5] = { [1] = 9, 8, [4] = 4 };
void main(void) {
    INIT();
    struct S l = { .b = 0x0506, .a = 2 };
    OUT(s.a); OUT16(s.b); OUT(s.c[0]); OUT(s.c[1]);
    OUT(t.a); OUT16(t.b); OUT(t.c[0]); OUT(t.c[1]);
    for (uint8_t i = 0; i < 5; i++) OUT(arr[i]);
    OUT(l.a); OUT16(l.b); OUT(l.c[0]);
    FIN();
}
"#,
        &[1, 0, 0, 7, 8, 0, 0x34, 0x12, 3, 0, 0, 9, 8, 0, 4, 2, 6, 5, 0],
    ),
    (
        "punteros a punteros",
        r#"
char buf[4] = "abc";
uint8_t nums[3] = {10, 20, 30};
void set(char **pp) { *pp = &buf[1]; }
void next(char **pp) { (*pp)++; }
void take(uint8_t **pp, uint8_t k) { OUT(*(*pp + k)); }
uint8_t advance(char **pp) { uint8_t c = **pp; (*pp)++; return c; }
void main(void) {
    INIT();
    char *q = &buf[0];
    set(&q);
    OUT(*q);
    next(&q);
    OUT(*q);
    char **r = &q;
    OUT((*r)[0]);
    OUT(r[0][1]);
    uint8_t *n = &nums[0];
    take(&n, 2);
    char *s = &buf[0];
    OUT(advance(&s)); OUT(advance(&s)); OUT(s == &buf[2]);
    FIN();
}
"#,
        &[b'b', b'c', b'c', 0, 30, b'a', b'b', 1],
    ),
    (
        "punteros globales con la direccion de un arreglo o de una variable",
        r#"
char buf[4] = "abc";
uint8_t n = 7;
uint8_t *pn = &n;
char *p = buf;
char *q = &buf[2];
char **pp = &q;
void main(void) {
    INIT();
    OUT(*p); OUT(p[1]); OUT(*q); OUT(**pp);
    *pn = 9;
    OUT(n);
    p = p + 1;
    OUT(*p);
    FIN();
}
"#,
        &[b'a', b'b', b'c', b'c', 9, b'b'],
    ),
    (
        "struct por valor: parametros y retorno",
        r#"
struct P { uint8_t a; uint16_t b; };
struct P mk(uint8_t a, uint16_t b) { struct P p; p.a = a; p.b = b; return p; }
uint16_t sum(struct P p, uint8_t k) { p.a = p.a + k; return p.a + p.b; }
struct P twice(struct P p) { struct P r; r.a = p.a * 2; r.b = p.b * 2; return r; }
struct P pick(uint8_t first, struct P x, struct P y) { if (first) return x; return y; }
struct P twice_of(struct P p) { return twice(p); }
void main(void) {
    INIT();
    struct P q = mk(3, 1000);
    OUT(q.a); OUT16(q.b);
    OUT16(sum(q, 10));
    OUT(q.a);
    struct P r;
    r = twice(q);
    OUT(r.a); OUT16(r.b);
    mk(9, 9);
    struct P s = pick(0, q, r);
    OUT(s.a);
    s = pick(1, q, r);
    OUT(s.a);
    r = twice_of(r);
    OUT(r.a); OUT16(r.b);
    FIN();
}
"#,
        &[3, 0xE8, 0x03, 0xF5, 0x03, 3, 6, 0xD0, 0x07, 6, 3, 12, 0xA0, 0x0F],
    ),
];

/// Punteros a texto en la memoria de programa y arreglos locales.
const POINTERS: (&str, &str, &[u8]) = (
    "punteros a texto y arreglos locales",
    r#"
const char saludo[] = "HOLA";
const uint8_t primos[] = {2, 3, 5, 7};
const char *actual = "AB";
volatile uint8_t k = 2;
static uint8_t largo(const char *s) { uint8_t n = 0; while (*s++) n++; return n; }
static uint8_t suma(const uint8_t *p, uint8_t n) { uint8_t t = 0; for (uint8_t i = 0; i < n; i++) t += p[i]; return t; }
static void escribe(const char *s) { while (*s) { OUT(*s); ++s; } }
static void locales(void) {
    uint8_t v[5] = {9, 8, 7};
    char t[] = "xy";
    v[k] += 1;
    for (uint8_t i = 0; i < 5; i++) OUT(v[i]);
    OUT(t[0]); OUT(t[1]); OUT(t[2]); OUT(sizeof(t));
}
void main(void) {
    INIT();
    OUT(largo(saludo)); OUT(largo("")); OUT(largo("PyxPic"));
    OUT(suma(primos, 4));
    escribe(saludo + 2);
    escribe(actual); actual = k ? "CD" : "EF"; escribe(actual); OUT(actual[1]); OUT(*(actual + 1));
    const char *p = saludo; p += k; OUT(*p); p--; OUT(*p++); OUT(*p);
    locales(); locales();
    FIN();
}
"#,
    &[4, 0, 6, 17, b'L', b'A', b'A', b'B', b'C', b'D', b'D', b'D', b'L', b'O', b'L', 9, 8, 8, 0, 0, b'x', b'y', 0, 3, 9, 8, 8, 0, 0, b'x', b'y', 0, 3],
);

/// Corre hasta `FIN()` y devuelve los bytes emitidos.
fn run(image: &Image, name: &str) -> Vec<u8> {
    let mut s = Sim::new(image);
    let (mut out, mut strobe) = (Vec::new(), 0u8);
    for _ in 0..3_000_000 {
        s.step();
        let c = s.read(0x07);
        if (c ^ strobe) & 1 != 0 {
            // solo cuenta con RC0 ya como salida (antes el puerto se esta inicializando)
            if s.read(0x87) & 1 == 0 {
                out.push(s.read(0x08));
            }
            strobe = c;
        }
        if s.read(0x06) & 1 != 0 && s.read(0x86) & 1 == 0 {
            return out;
        }
    }
    panic!("{name}: el programa no llego al final; emitio {out:?}");
}

fn ours(name: &str, source: &str) -> Image {
    build(name, source).image
}

fn build(name: &str, source: &str) -> pyxpic_pic14::Compiled {
    let r = compile("t.c", source, &options());
    assert!(!r.has_errors(), "{name}: {:?}", r.diagnostics);
    let mut module = r.module.expect("sin errores hay modulo");
    pyxpic_ir::opt::optimize(&mut module);
    pyxpic_pic14::compile(&module, &pyxpic_pic14::Options::default()).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn source_of(body: &str) -> String {
    // `i_de` es una funcion auxiliar para tener un valor que no es constante
    format!("{PRELUDE}\nstatic uint8_t i_de(uint8_t v) {{ return v; }}\n{body}")
}

#[test]
fn programs_give_the_expected_bytes() {
    let mut wrong = Vec::new();
    for (name, body, want) in PROGRAMS.iter().chain([&POINTERS, &INT24, &OLD_XC8, &ASM_INLINE, &ARRAYS]) {
        let got = run(&ours(name, &source_of(body)), name);
        if &got != want {
            wrong.push(format!(
                "{name}:
  esperado {want:02X?}
  PyxPic   {got:02X?}"
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "{}",
        wrong.join(
            "
"
        )
    );
}

#[test]
fn programs_behave_like_the_xc8_build() {
    let (Ok(xc8), Ok(dfp)) = (std::env::var("PYXPIC_TEST_XC8_CC"), std::env::var("PYXPIC_TEST_XC8_DFP")) else {
        eprintln!("omitida: indica PYXPIC_TEST_XC8_CC y PYXPIC_TEST_XC8_DFP");
        return;
    };
    let dir = std::env::temp_dir().join(format!("pyxpic-c-xc8-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut differences = Vec::new();
    for (k, (name, body, _)) in PROGRAMS.iter().chain([&POINTERS, &BITS, &INT24, &OLD_XC8, &ASM_INLINE, &ARRAYS]).enumerate() {
        let source = source_of(body);
        std::fs::write(dir.join(format!("p{k}.c")), &source).unwrap();
        let o = Command::new(&xc8).current_dir(&dir).args(["-mcpu=16F887", &format!("-mdfp={dfp}"), &format!("p{k}.c"), "-o", &format!("p{k}.hex")]).output().unwrap();
        assert!(o.status.success(), "{name}: XC8 fallo:\n{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        let theirs = run(&Image::from_intel_hex(&std::fs::read_to_string(dir.join(format!("p{k}.hex"))).unwrap()).unwrap(), name);
        let mine = run(&ours(name, &source), name);
        if theirs != mine {
            differences.push(format!("{name}:\n  XC8:    {theirs:02X?}\n  PyxPic: {mine:02X?}"));
        } else {
            eprintln!("{name}: {} bytes iguales que XC8", mine.len());
        }
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

/// Enteros de 24 bits de XC8 (#97): aritmetica, signo, division, struct, sizeof y `<stdint.h>`; tambien entra en la comparacion con XC8.
const INT24: (&str, &str, &[u8]) = (
    "__int24",
    r#"
#include <stdint.h>
void out24(uint32_t v) { OUT16(v); OUT(v >> 16); }
#define OUT24(v) out24((uint32_t)(v))
__int24 a = -100000;
__uint24 b = 0xABCDEF;
uint24_t c;
struct S { uint8_t x; __uint24 y; } s;
__int24 tri(__int24 p) { return p * 3 - 7; }
void main(void) {
    INIT();
    __int24 n = (__int24)i_de(200) * -300;
    __uint24 u = b + i_de(0x12);
    OUT24(n); OUT24(u);
    OUT24(a + b);
    OUT24(tri(a));
    OUT24(b >> 4); OUT24(a >> 3);
    OUT24(b / i_de(100)); OUT24(a % i_de(77)); OUT24(a / i_de(7));
    OUT(a < 0); OUT(b > 0x800000); OUT(n < a);
    s.y = u; c = s.y; OUT24(c);
    OUT(sizeof(__int24)); OUT(sizeof(s));
    long l = a; OUT32(l);
    OUT32((uint32_t)(__uint24)-1);
    OUT(INT24_MAX == 8388607L);
    FIN();
}
"#,
    &[
        0xA0, 0x15, 0xFF, 0x01, 0xCE, 0xAB, 0x4F, 0x47, 0xAA, 0x19, 0x6C, 0xFB, 0xDE, 0xBC, 0x0A, 0x2C, 0xCF, 0xFF, 0xD1, 0xB7, 0x01, 0xCA, 0xFF, 0xFF, 0x33, 0xC8, 0xFF, 0x01, 0x01, 0x00, 0x01, 0xCE,
        0xAB, 0x03, 0x04, 0x60, 0x79, 0xFE, 0xFF, 0xFF, 0xFF, 0xFF, 0x00, 0x01,
    ],
);

/// `__IDLOC` y `__CONFIG` (#99): XC8 4.00 los rechaza con el aviso 1374 y no escribe nada; las macros de version tambien entran en la comparacion.
const OLD_XC8: (&str, &str, &[u8]) = (
    "__IDLOC y __CONFIG",
    r#"
__IDLOC(1234);
__CONFIG(0x3FF1);
void main(void) {
    INIT();
    OUT16(__XC8_VERSION);
    OUT(__XC8 + __XC);
    OUT(_XC8_MODE_);
    FIN();
}
"#,
    &[0x40, 0x9C, 0x02, 0x00],
);

/// `asm("...")` con variables de C (#101): `_x` nombra al global, `banksel` cambia el banco, el codigo va en linea y entra en la comparacion con XC8.
const ASM_INLINE: (&str, &str, &[u8]) = (
    "asm() en linea con variables de C",
    r#"
uint8_t x, z;
uint8_t y = 5;
void main(void) {
    INIT();
    x = i_de(7);
    asm("banksel _x");
    asm("movf _x,w");
    asm("movwf _y");
    asm("incf _y,f");
    OUT(y);
    asm("banksel OPTION_REG");
    asm("movf OPTION_REG,w");
    asm("banksel _z");
    asm("movwf _z");
    OUT(z);
    asm("movlw 3\nmovwf _z\nagain: decfsz _z,f\ngoto again");
    OUT(z);
    asm("movf _x,w\naddlw 1\nmovwf _z");
    OUT(z);
    FIN();
}
"#,
    &[0x08, 0xFF, 0x00, 0x08],
);

/// Arreglos de elementos de varios bytes (#112): `uint16_t`, `int16_t`, `uint32_t` y `int8_t`, globales y locales, con inicializador, con indice
/// variable, por puntero y con `sizeof`; tambien entra en la comparacion con XC8.
const ARRAYS: (&str, &str, &[u8]) = (
    "arreglos de varios bytes",
    r#"
uint16_t g[4] = {1000, 2, 65535, 300};
int16_t s[3] = {-5, 200, -300};
int8_t b[4] = {-1, 5, -128, 127};
uint32_t w[2];
uint8_t k;
void part_global(void) {
    OUT16(g[0]); OUT16(g[2]); OUT16(g[i_de(3)]);
    g[1] = 513; OUT16(g[1]);
    k = i_de(1); g[k] += 1000; OUT16(g[k]); g[k]++; OUT16(g[1]);
}
void part_signed(void) {
    OUT16(s[0]); OUT16(s[2]); OUT(s[i_de(1)] > 100);
    OUT16((uint16_t)(s[0] * 3));
    OUT(b[0]); OUT(b[2]); OUT(b[i_de(3)]);
}
void part_long(void) {
    w[1] = 0x12345678UL; OUT32(w[1]); w[0] = w[1] >> 4; OUT32(w[0]);
}
void part_local(void) {
    uint16_t loc[3] = {7, 40000, 9};
    uint16_t pl[2];
    OUT16(loc[1]); loc[2] = loc[1] + loc[0]; OUT16(loc[2]);
    pl[0] = 1; pl[1] = pl[0] + 0x1234; OUT16(pl[1]);
}
void part_pointer(void) {
    uint16_t *p = g; p++; OUT16(*p); OUT16(p[2]);
    OUT(sizeof(g)); OUT(sizeof(g[0])); OUT(sizeof(w) / sizeof(w[0]));
    uint16_t sum = 0;
    for (uint8_t i = 0; i < 4; i++) sum += g[i];
    OUT16(sum);
}
void main(void) {
    INIT();
    part_global(); part_signed(); part_long(); part_local(); part_pointer();
    FIN();
}
"#,
    &[
        0xE8, 0x03, 0xFF, 0xFF, 0x2C, 0x01, 0x01, 0x02, 0xE9, 0x05, 0xEA, 0x05, // global
        0xFB, 0xFF, 0xD4, 0xFE, 0x01, 0xF1, 0xFF, 0xFF, 0x80, 0x7F, // con signo y int8_t
        0x78, 0x56, 0x34, 0x12, 0x67, 0x45, 0x23, 0x01, // uint32_t
        0x40, 0x9C, 0x47, 0x9C, 0x35, 0x12, // locales
        0xEA, 0x05, 0x2C, 0x01, 0x08, 0x02, 0x02, 0xFD, 0x0A, // puntero, sizeof y suma
    ],
);

/// Programa de `__bit` (#98): tambien entra en la comparacion con XC8.
const BITS: (&str, &str, &[u8]) = (
    "__bit",
    r#"
__bit even;
__bit odd;
void main(void) {
    INIT();
    even = 2;
    odd = 3;
    OUT(even);
    OUT(odd);
    static __bit runtime;
    runtime = i_de(2);
    OUT(runtime);
    runtime = i_de(3);
    OUT(runtime);
    FIN();
}
"#,
    &[0, 1, 0, 1],
);

#[test]
fn idloc_and_config_are_ignored_with_a_warning_like_xc8() {
    let source = source_of(OLD_XC8.1);
    let r = compile("t.c", &source, &options());
    assert!(!r.has_errors(), "{:?}", r.diagnostics);
    let ignored: Vec<_> = r.diagnostics.iter().filter(|d| d.warning && d.code == "PYC2027").collect();
    assert_eq!(ignored.len(), 2, "{:?}", r.diagnostics);
    assert!(ignored[0].message.starts_with("__IDLOC") && ignored[1].message.starts_with("__CONFIG"));
    assert_eq!(run(&ours(OLD_XC8.0, &source), OLD_XC8.0), OLD_XC8.2);
}

#[test]
fn asm_in_line_has_no_call_and_no_body_of_its_own() {
    let c = build(ASM_INLINE.0, &source_of(ASM_INLINE.1));
    assert!(c.functions.iter().all(|(n, _)| !n.starts_with("__asm")), "quedo una funcion auxiliar: {:?}", c.functions);
    assert!(!c.listing.contains("__asm"), "queda una llamada o etiqueta de la funcion auxiliar");
    assert_eq!(run(&c.image, ASM_INLINE.0), ASM_INLINE.2);
}

/// Lo que no cabe dentro de una funcion de C da error con la linea.
#[test]
fn asm_in_line_rejects_what_would_break_the_function() {
    for (what, body, code) in [
        ("RETURN", r#"void main(void) { asm("return"); }"#, "ASM007"),
        ("simbolo inexistente", r#"void main(void) { asm("movf _nada,w"); }"#, "ASM005"),
        ("banksel inexistente", r#"void main(void) { asm("banksel _nada"); }"#, "ASM005"),
    ] {
        let source = source_of(body);
        let r = compile("t.c", &source, &options());
        let module = r.module.expect("compila a IR");
        let err = pyxpic_pic14::compile(&module, &pyxpic_pic14::Options::default()).err().unwrap_or_else(|| panic!("{what} compilo"));
        assert!(format!("{err:?}").contains(code), "{what}: {err:?}");
    }
}

#[test]
fn xc8_bit_keeps_only_the_least_significant_bit_on_conversion() {
    assert_eq!(run(&ours(BITS.0, &source_of(BITS.1)), BITS.0), BITS.2);
}

/// Lo que XC8 rechaza de `__bit` tambien da error aqui.
#[test]
fn xc8_bit_restrictions_are_errors() {
    for (what, body) in [
        ("local", "void main(void) { __bit b; b = 1; }"),
        ("parametro", "void f(__bit b) { PORTB = b; } void main(void) { f(1); }"),
        ("inicializado", "__bit b = 1; void main(void) {}"),
        ("static inicializado", "void main(void) { static __bit b = 1; }"),
        ("arreglo", "__bit b[4]; void main(void) {}"),
        ("sizeof", "__bit b; void main(void) { PORTB = sizeof(b); }"),
        ("sizeof de tipo", "void main(void) { PORTB = sizeof(__bit); }"),
        ("miembro", "struct { __bit a; } s; void main(void) {}"),
    ] {
        let source = source_of(body);
        assert!(pyxpic_c::compile_object("t.c", &source, &options()).is_err(), "{what} compilo");
    }
}

#[test]
fn the_interrupt_runs_and_shares_volatile_variables_with_main() {
    let source = source_of(
        r#"
volatile uint8_t ticks;
void __interrupt() isr(void) {
    if (PIR1bits.TMR2IF) { PIR1bits.TMR2IF = 0; ticks++; }
}
void main(void) {
    INIT();
    while (ticks < 3) {}
    OUT(ticks);
    FIN();
}
"#,
    );
    let image = ours("interrupcion", &source);
    let mut s = Sim::new(&image);
    let mut raised = 0;
    for step in 0..200_000 {
        s.step();
        // el simulador no genera interrupciones: se activa la bandera y se fuerza cada 500 pasos
        if step % 500 == 499 && raised < 3 && s.read(0x87) == 0 {
            s.write(0x0C, 0x02);
            s.write(0x0B, 0x80);
            s.interrupt();
            raised += 1;
        }
        if s.read(0x06) & 1 != 0 && s.read(0x86) & 1 == 0 {
            assert_eq!(s.read(0x08), 3);
            return;
        }
    }
    panic!("el programa no vio las tres interrupciones");
}

#[test]
fn delays_take_exactly_the_requested_cycles() {
    // a 4 MHz un ciclo de instruccion es 1 us
    let c = build("esperas", &source_of("void main(void) { INIT(); __delay_ms(5); __delay_us(200); NOP(); _delay(77); FIN(); }"));
    assert_eq!(c.timing.iter().map(|t| t.cycles).collect::<Vec<_>>(), vec![5000, 200, 1, 77]);
    // y en el simulador: lo que añade la espera entre dos salidas
    let gap = |body: &str| {
        let mut s = Sim::new(&ours("espera", &source_of(body)));
        let (mut marks, mut strobe) = (Vec::new(), 0);
        while marks.len() < 2 && s.cycles < 100_000 {
            s.step();
            let c = s.read(0x07) & 1;
            if c != strobe && s.read(0x87) & 1 == 0 {
                marks.push(s.cycles);
                strobe = c;
            }
        }
        marks[1] - marks[0]
    };
    let base = gap("void main(void) { INIT(); OUT(1); OUT(2); FIN(); }");
    let timed = gap("void main(void) { INIT(); OUT(1); __delay_ms(5); OUT(2); FIN(); }");
    assert_eq!(timed - base, 5000);
}

/// Lo que no se admite es un error con su linea, nunca un `.hex` distinto de lo que dice el fuente.
#[test]
fn unsupported_and_wrong_code_is_reported_with_its_line() {
    let cases: &[(&str, &str)] = &[
        ("uint8_t ***p;", "PYC2001"),
        // un struct por valor se pasa desde una variable; el resultado de otra funcion no se usa dentro de una expresion
        ("struct a { int x; }; struct a g(void) { struct a r; r.x = 1; return r; } void f(struct a v) {} void main(void) { f(g()); }", "PYC2024"),
        ("struct a { int x; }; struct a g(void) { struct a r; r.x = 1; return r; } void main(void) { int y = g().x; }", "PYC2001"),
        ("void main(void) { goto fin; }", "PYC2017"),
        ("uint8_t b[2]; uint8_t f(const uint8_t *p) { return *p; } void main(void) { f(b); }", "PYC2001"),
        ("void main(void) { const char *p = \"a\"; uint8_t v = p; }", "PYC2024"),
        ("void main(void) { const char *p = \"a\"; p = p * 2; }", "PYC2024"),
        ("const char **p; void main(void) {}", "PYC2001"),
        ("const char *f(void); void main(void) {}", "PYC2001"),
        ("const uint16_t t[4] = {1, 2, 3, 4}; void main(void) {}", "PYC2001"),
        ("uint16_t t[128]; void main(void) {}", "PYC2008"),
        ("void main(void) { asm(5); }", "PYC2001"),
        ("uint8_t x; void main(void) { x = x % 1.5; }", "PYC2004"),
        ("void main(void) { x = 1; }", "PYC2006"),
        ("void main(void) { printf(\"hola\"); }", "PYC2006"),
        ("const uint8_t k = 1; void main(void) { k = 2; }", "PYC2011"),
        ("uint8_t b[4]; void main(void) { b[4] = 0; }", "PYC2012"),
        ("void main(void) { STATUS = 0; }", "PYC2013"),
        ("void main(void) { STATUSbits.RP0 = 1; }", "PYC2013"),
        ("void main(void) { uint8_t n = 1; __delay_ms(n); }", "PYC2015"),
        ("void f(uint8_t a) {} void main(void) { f(); }", "PYC2016"),
        ("void main(void) { break; }", "PYC2017"),
        ("void f(void) {}", "PYC2018"),
        ("void f(uint8_t n) { if (n) f(n - 1); } void main(void) { f(3); }", "PYC2019"),
        ("void a(void){} void b(void){a();} void c(void){b();} void d(void){c();} void e(void){d();} void f(void){e();} void g(void){f();} void h(void){g();} void main(void){h();}", "PYC2021"),
        ("#pragma config NOEXISTE = ON\nvoid main(void) {}", ""),
        ("void main(void) { int x = ; }", "PYC2001"),
    ];
    for (body, code) in cases {
        let r = compile("t.c", &format!("#include <xc.h>\n{body}\n"), &options());
        if code.is_empty() {
            // los nombres de configuracion los valida la CLI con el Device Pack
            assert_eq!(r.config, vec![("NOEXISTE".to_string(), "ON".to_string())]);
            continue;
        }
        let found = r.diagnostics.iter().find(|d| !d.warning).unwrap_or_else(|| panic!("sin error: {body}"));
        assert_eq!(found.code, *code, "{body}: {found}");
        assert!(r.module.is_none(), "{body}");
        // "falta main" no tiene una linea que señalar
        assert!(found.line >= 1 || *code == "PYC2018", "{body}: {found}");
    }
}

/// `__persistent`: tras un reinicio (el simulador conserva la RAM al reiniciarse) el arranque no borra esas variables y si las demas.
#[test]
fn persistent_variables_survive_a_reset() {
    let source = source_of(
        r#"
__persistent uint8_t kept;
__persistent uint8_t table[3];
uint8_t plain = 0;
uint8_t plain_table[3];
void main(void) {
    INIT();
    OUT(kept); OUT(table[1]); OUT(plain); OUT(plain_table[2]);
    kept++; table[1] += 2; plain = 9; plain_table[2] = 9;
    FIN();
}
"#,
    );
    let compiled = build("persistent", &source);
    let first = run(&compiled.image, "persistent");
    assert_eq!(first, [0, 0, 0, 0]);
    // segunda vez: se reinicia sin borrar la RAM (como un MCLR o un reinicio del perro guardian)
    let mut s = Sim::new(&compiled.image);
    let (mut out, mut strobe) = (Vec::new(), 0u8);
    for pass in 0..2 {
        for _ in 0..3_000_000 {
            s.step();
            let c = s.read(0x07);
            if (c ^ strobe) & 1 != 0 {
                if s.read(0x87) & 1 == 0 {
                    out.push(s.read(0x08));
                }
                strobe = c;
            }
            if s.read(0x06) & 1 != 0 && s.read(0x86) & 1 == 0 {
                break;
            }
        }
        if pass == 0 {
            out.clear();
            // un reinicio que no corta la alimentacion: la RAM de datos se conserva y los registros vuelven a su valor de reset
            let saved: Vec<(usize, u8)> = [0x20usize..0x80, 0xA0..0xF0, 0x110..0x170, 0x190..0x1F0].into_iter().flatten().map(|a| (a, s.read(a))).collect();
            s.reset();
            for (a, v) in saved {
                s.write(a, v);
            }
            strobe = 0;
        }
    }
    // la segunda pasada ve lo que dejo la primera: kept = 1 y table[1] = 2; las demas, a cero otra vez
    assert_eq!(out, [1, 2, 0, 0]);
}

/// Una funcion que llaman `main` y la interrupcion (directa e indirectamente) se duplica, como en XC8, en vez de rechazarse.
#[test]
fn functions_shared_by_main_and_the_interrupt_are_duplicated() {
    let source = source_of(
        r#"
volatile uint8_t ticks;
volatile uint16_t total;
uint16_t add(uint16_t a, uint8_t b) { uint16_t t = a; t += b; return t; }
void bump(void) { total = add(total, 2); }
void __interrupt() isr(void) {
    if (PIR1bits.TMR2IF) { PIR1bits.TMR2IF = 0; ticks++; bump(); }
}
void main(void) {
    INIT();
    bump();
    while (ticks < 3) {}
    OUT((uint8_t)total);
    FIN();
}
"#,
    );
    let image = ours("duplicada", &source);
    let mut s = Sim::new(&image);
    let (mut raised, mut out) = (0, Vec::new());
    for step in 0..400_000 {
        s.step();
        if step % 700 == 699 && raised < 3 && s.read(0x87) == 0 {
            s.write(0x0C, 0x02);
            s.write(0x0B, 0x80);
            s.interrupt();
            raised += 1;
        }
        if s.read(0x06) & 1 != 0 && s.read(0x86) & 1 == 0 {
            out = vec![s.read(0x08)];
            break;
        }
    }
    assert_eq!(raised, 3);
    // 2 de la llamada de main y 3 x 2 de las interrupciones, cada una con su copia de `add`
    assert_eq!(out, [8], "el programa no termino o sumo mal");
}

/// La biblioteca no aplica estos modificadores: tienen que dar error, no imprimir otra cosa que XC8.
#[test]
fn printf_rejects_the_modifiers_it_would_ignore() {
    // lo admitido sigue compilando
    for format in ["%5d", "%05d", "%-4d", "%.2f", "%c"] {
        let source = source_of(&format!(
            "#include <stdio.h>
void main(void) {{ printf(\"{format}\", 1); }}"
        ));
        assert!(pyxpic_c::compile_object("t.c", &source, &options()).is_ok(), "{format}");
    }
    for format in ["%.3d", "%8s", "%.4s", "%-6c", "%6.2f"] {
        let value = match format.chars().last() {
            Some('s') => "\"ab\"",
            _ => "1",
        };
        let source = source_of(&format!(
            "#include <stdio.h>
void main(void) {{ printf(\"{format}\", {value}); }}"
        ));
        // `compile_object`: `compile` no enlaza la biblioteca y fallaria antes de leer el formato
        let error = pyxpic_c::compile_object("t.c", &source, &options()).err().map(|e| e.to_string());
        assert!(error.as_ref().is_some_and(|e| e.contains("en printf") || e.contains("de printf")), "{format}: {error:?}");
    }
}

// ---- bateria enlazada contra XC8 (#110): biblioteca, float, varios archivos, bancos altos e interrupciones ----

/// (nombre, archivos, bytes esperados). El primer archivo lleva `main`; cada uno recibe `PRELUDE`.
type Linked = (&'static str, &'static [&'static str], &'static [u8]);

const LINKED: &[Linked] = &[
    (
        "string, stdlib y ctype",
        &[r#"
#include <string.h>
#include <stdlib.h>
#include <ctype.h>
char buf[12];
void main(void) {
    INIT();
    strcpy(buf, "Hola");
    OUT(strlen(buf)); OUT(strcmp(buf, "Hola") == 0); OUT(strcmp(buf, "Holb") < 0);
    strcat(buf, "42"); OUT(strlen(buf)); OUT(buf[4]);
    memset(buf, 'x', 3); OUT(buf[0]); OUT(buf[2]); OUT(buf[3]);
    char ab[3] = "AB"; memcpy(buf, ab, 2); OUT(buf[1]); OUT(memcmp(buf, ab, 2) == 0);
    OUT16(atoi("-1234")); OUT32(atol("100000"));
    OUT16(abs(-300)); OUT32(labs(-70000L));
    OUT(toupper('q')); OUT(tolower('Q')); OUT(isdigit('7') != 0); OUT(isdigit('a') != 0); OUT(isalpha('z') != 0); OUT(isspace(' ') != 0);
    FIN();
}
"#],
        &[4, 1, 1, 6, 52, 120, 120, 97, 66, 1, 46, 251, 160, 134, 1, 0, 44, 1, 112, 17, 1, 0, 81, 113, 1, 0, 1, 1],
    ),
    (
        "strrchr, strstr y memchr",
        &[r#"
#include <string.h>
char buf[8] = {'a', 'b', 'c', 'a', 'b', 'd', 0};
char n1[] = "cab", n2[] = "abd", n3[] = "zz";
void main(void) {
    INIT();
    OUT((uint8_t)(strrchr(buf, 'b') - buf)); OUT(strrchr(buf, 'z') == 0);
    OUT((uint8_t)(strstr(buf, n1) - buf)); OUT(strstr(buf, n2) == buf + 3); OUT(strstr(buf, n3) == 0);
    OUT((uint8_t)((char *)memchr(buf, 'd', 6) - buf)); OUT(memchr(buf, 'd', 5) == 0);
    FIN();
}
"#],
        &[4, 1, 2, 1, 1, 5, 1],
    ),
    (
        "memcpy y memcmp con un literal",
        &[r#"
#include <string.h>
char buf[6];
void main(void) {
    INIT();
    memcpy(buf, "AB", 2); OUT(buf[0]); OUT(buf[1]);
    OUT(memcmp(buf, "AB", 2) == 0); OUT(memcmp(buf, "AC", 2) < 0);
    FIN();
}
"#],
        &[65, 66, 1, 1],
    ),
    (
        "sprintf",
        &[r#"
#include <stdio.h>
char buf[24];
static void emite(void) { for (char *p = buf; *p; p++) OUT(*p); OUT(0); }
void main(void) {
    INIT();
    sprintf(buf, "%d|%u|%x|%X", -42, 50000u, 0xbeef, 0xbeef); emite();
    sprintf(buf, "%5d|%05d|%-4d|", 42, 42, 7); emite();
    sprintf(buf, "%c%s%%", 'A', "bc"); emite();
    sprintf(buf, "%ld|%lu", -100000L, 3000000000UL); emite();
    OUT(sprintf(buf, "%d", 12345));
    FIN();
}
"#],
        &[
            45, 52, 50, 124, 53, 48, 48, 48, 48, 124, 98, 101, 101, 102, 124, 66, 69, 69, 70, 0, 32, 32, 32, 52, 50, 124, 48, 48, 48, 52, 50, 124, 55, 32, 32, 32, 124, 0, 65, 98, 99, 37, 0, 45, 49,
            48, 48, 48, 48, 48, 124, 51, 48, 48, 48, 48, 48, 48, 48, 48, 48, 0, 5,
        ],
    ),
    (
        "float y math",
        &[r#"
#include <math.h>
union { float f; uint32_t u; } v;
volatile float a = 7.5f, b = -2.25f;
static void emite(float x) { v.f = x; OUT32(v.u); }
void main(void) {
    INIT();
    emite(a + b); emite(a - b); emite(a * b); emite(a / 2.5f);
    OUT(a > b); OUT(b < 0); OUT16((int)(a * 100)); OUT16((int)b);
    emite(fabs(b)); emite(floor(b)); emite(ceil(b)); emite(sqrt(16.0f));
    emite((float)30000u);
    FIN();
}
"#],
        &[0, 0, 168, 64, 0, 0, 28, 65, 0, 0, 135, 193, 0, 0, 64, 64, 1, 1, 238, 2, 254, 255, 0, 0, 16, 64, 0, 0, 64, 192, 0, 0, 0, 192, 0, 0, 128, 64, 0, 96, 234, 70],
    ),
    (
        "float con punteros y arreglos",
        &[r#"
union { float f; uint32_t u; } v;
float tab[3] = {1.5f, 2.5f, -4.0f};
float one;
static void emite(float x) { v.f = x; OUT32(v.u); }
static void suma(float *dst, float x) { *dst += x; }
static float total(const float *p, uint8_t n) {
    float t = 0;
    for (uint8_t i = 0; i < n; i++) t += p[i];
    return t;
}
void main(void) {
    INIT();
    float loc[2] = {0.5f, 8.0f};
    float *p = &one;
    *p = 3.0f; emite(one);
    suma(&one, 1.25f); emite(one);
    emite(total(tab, 3));
    p = tab; p++; emite(*p); emite(p[1]);
    tab[i_de(0)] = loc[1] * 2.0f; emite(tab[0]);
    p = &loc[1]; *p /= 4.0f; emite(loc[1]);
    OUT(sizeof(float *)); OUT(sizeof(tab)); OUT((uint8_t)(p - loc));
    OUT(*p > loc[0]);
    FIN();
}
"#],
        &[0, 0, 64, 64, 0, 0, 136, 64, 0, 0, 0, 0, 0, 0, 32, 64, 0, 0, 128, 192, 0, 0, 128, 65, 0, 0, 0, 64, 2, 12, 1, 1],
    ),
    (
        "printf con %e",
        &[r#"
#include <stdio.h>
char buf[24];
static void emite(void) { for (char *p = buf; *p; p++) OUT(*p); OUT(0); }
void main(void) {
    INIT();
    sprintf(buf, "%e", 1.5f); emite();
    sprintf(buf, "%e", 12345.0f); emite();
    sprintf(buf, "%.2e", 0.001953125f); emite();
    sprintf(buf, "%E", -250.0f); emite();
    sprintf(buf, "%e", 0.0f); emite();
    FIN();
}
"#],
        &[49, 46, 53, 48, 48, 48, 48, 48, 101, 43, 48, 48, 0, 49, 46, 50, 51, 52, 53, 48, 48, 101, 43, 48, 52, 0, 49, 46, 57, 53, 101, 45, 48, 51, 0, 45, 50, 46, 53, 48, 48, 48, 48, 48, 69, 43, 48, 50, 0, 48, 46, 48, 48, 48, 48, 48, 48, 101, 43, 48, 48, 0],
    ),
    (
        "printf con %g",
        &[r#"
#include <stdio.h>
char buf[24];
static void emite(void) { for (char *p = buf; *p; p++) OUT(*p); OUT(0); }
void main(void) {
    INIT();
    sprintf(buf, "%g", 1.5f); emite();
    sprintf(buf, "%g", 100000.0f); emite();
    sprintf(buf, "%g", 1000000.0f); emite();
    sprintf(buf, "%g", 0.0001f); emite();
    sprintf(buf, "%g", 0.00001f); emite();
    sprintf(buf, "%.3g", 3.14159f); emite();
    sprintf(buf, "%g", -0.5f); emite();
    FIN();
}
"#],
        &[49, 46, 53, 0, 49, 48, 48, 48, 48, 48, 0, 49, 101, 43, 48, 54, 0, 48, 46, 48, 48, 48, 49, 0, 49, 101, 45, 48, 53, 0, 51, 46, 49, 52, 0, 45, 48, 46, 53, 0],
    ),
    (
        "atof y strtod",
        &[r#"
#include <stdlib.h>
union { float f; uint32_t u; } v;
char num[12] = "-12.5e1x";
static void emite(float x) { v.f = x; OUT32(v.u); }
void main(void) {
    INIT();
    char *end;
    emite(atof("2.5")); emite(atof("-0.1")); emite(atof("123.456")); emite(atof("1e3")); emite(atof("  7")); emite(atof("abc"));
    emite(atof("31415.9265")); emite(atof("6.02e23")); emite(atof("1.5e-5"));
    emite(strtod(num, &end)); OUT((uint8_t)(end - num));
    FIN();
}
"#],
        &[0, 0, 32, 64, 205, 204, 204, 189, 120, 233, 246, 66, 0, 0, 122, 68, 0, 0, 224, 64, 0, 0, 0, 0, 218, 111, 245, 70, 248, 244, 254, 102, 131, 168, 123, 55, 0, 0, 250, 194, 7],
    ),
    (
        "varios archivos con extern",
        &[
            r#"
extern uint16_t total;
extern uint8_t tabla[4];  // `extern const` todavia no (#105)
void acumula(uint8_t v);
void main(void) {
    INIT();
    for (uint8_t i = 0; i < 4; i++) acumula(tabla[i]);
    OUT16(total);
    total = 1000; acumula(1); OUT16(total);
    FIN();
}
"#,
            r#"
uint16_t total;
uint8_t tabla[4] = {10, 20, 30, 200};
void acumula(uint8_t v) { total += v; }
"#,
        ],
        &[4, 1, 233, 3],
    ),
    (
        "arreglos en bancos altos",
        &[r#"
uint8_t a[80], b[80], c[80];
// con `const uint8_t *` PyxPic no admite pasar un arreglo de RAM
uint16_t suma(uint8_t *p) { uint16_t s = 0; for (uint8_t i = 0; i < 80; i++) s += p[i]; return s; }
void main(void) {
    INIT();
    for (uint8_t i = 0; i < 80; i++) { a[i] = i; b[i] = (uint8_t)(i * 3); c[i] = (uint8_t)(255 - i); }
    OUT16(suma(a)); OUT16(suma(b)); OUT16(suma(c));
    uint8_t *p = &c[79]; *p = 7; OUT(c[79]); OUT(b[79]); OUT(a[79]);
    FIN();
}
"#],
        &[88, 12, 8, 37, 88, 67, 7, 237, 79],
    ),
    (
        "snprintf con formato y recorte (comparada con XC8)",
        &[r#"
#include <stdio.h>
char buf[32];
static void emite(void) { for (char *p = buf; *p; p++) OUT(*p); OUT(0); }
void main(void) {
    INIT();
    int n = snprintf(buf, 32, "%d|%u|%x|%X", -42, 50000u, 0xbeef, 0xbeef); emite(); OUT(n);
    n = snprintf(buf, 6, "abcdefghij"); emite(); OUT(n);
    FIN();
}
"#],
        b"-42|50000|beef|BEEF\x00\x13abcde\x00\x0a",
    ),
    (
        "errno y assert",
        &[r#"
#include <errno.h>
#include <assert.h>
void main(void) {
    INIT();
    errno = EDOM;
    OUT(errno);
    assert(errno == 33);
    OUT(ERANGE);
    FIN();
}
"#],
        &[33, 34],
    ),
    (
        "string.h y stdlib.h: strspn, strncat, strtok, qsort, bsearch...",
        &[r#"
#include <string.h>
#include <stdlib.h>
#include <inttypes.h>
char buf[24];
char text[12] = "a,b;;c,d";
struct pair { uint8_t key; uint8_t val; };
struct pair table[4];
int by_key(const void *a, const void *b) {
    const struct pair *x = (const struct pair *)a;
    const struct pair *y = (const struct pair *)b;
    return (int)x->key - (int)y->key;
}
void main(void) {
    INIT();
    strcpy(buf, "abcabxz");
    OUT(strspn(buf, "abc"));
    strcpy(buf, "hello world");
    OUT(strcspn(buf, " "));
    char *p = strpbrk(text, ";");
    OUT(p - text);
    strcpy(buf, "ab");
    strncat(buf, "cdefg", 3);
    OUT(strlen(buf)); OUT(buf[4]);
    char *t = strtok(text, ",;");
    OUT(*t);
    t = strtok(0, ",;"); OUT(*t);
    t = strtok(0, ",;"); OUT(*t);
    t = strtok(0, ",;"); OUT(*t);
    t = strtok(0, ",;"); OUT(t == 0);
    table[0].key = 30; table[0].val = 'c';
    table[1].key = 10; table[1].val = 'a';
    table[2].key = 40; table[2].val = 'd';
    table[3].key = 20; table[3].val = 'b';
    qsort((void *)&table[0], 4, sizeof(struct pair), by_key);
    OUT(table[0].val); OUT(table[1].val); OUT(table[2].val); OUT(table[3].val);
    struct pair want;
    want.key = 30;
    struct pair *f = (struct pair *)bsearch((void *)&want, (void *)&table[0], 4, sizeof(struct pair), by_key);
    OUT(f->val);
    want.key = 31;
    OUT(bsearch((void *)&want, (void *)&table[0], 4, sizeof(struct pair), by_key) == 0);
    FIN();
}
"#],
        &[5, 5, 3, 5, b'e', b'a', b'b', b'c', b'd', 1, b'a', b'b', b'c', b'd', b'c', 1],
    ),
    (
        "strtol y strtoul con endptr",
        &[r#"
#include <stdlib.h>
#include <errno.h>
char a[16] = "  -123xyz";
char b[16] = "0x1fG";
char c[16] = "12abc";
char d[4] = "xyz";
char *e;
static void part1(void) {
    OUT32(strtol(a, &e, 10)); OUT(e - a);
    OUT32(strtoul(b, &e, 16)); OUT(e - b);
}
static void part2(void) {
    OUT32(strtoul(b, &e, 0)); OUT(e - b);
    OUT32(strtol(c, &e, 10)); OUT(*e);
}
static void part3(void) {
    OUT32(strtol("77", 0, 8));
    errno = 0;
    OUT32(strtol("99999999999", 0, 10)); OUT(errno);
}
static void part4(void) {
    OUT32(strtoul("zz", &e, 36));
    OUT32(strtol(d, &e, 10)); OUT(e == d);
}
void main(void) {
    INIT();
    part1(); part2(); part3(); part4();
    FIN();
}
"#],
        &[0x85, 0xFF, 0xFF, 0xFF, 6, 31, 0, 0, 0, 4, 31, 0, 0, 0, 4, 12, 0, 0, 0, b'a', 63, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0x7F, 34, 0x0F, 0x05, 0, 0, 0, 0, 0, 0, 1],
    ),
    (
        "div, ldiv, udiv y uldiv",
        &[r#"
#include <stdlib.h>
static void a(void) {
    div_t q = div(-7, 2);
    OUT16(q.quot); OUT16(q.rem);
    ldiv_t l = ldiv(100000L, 7L);
    OUT32(l.quot); OUT32(l.rem);
}
static void b(void) {
    udiv_t u = udiv(50000u, 7u);
    OUT16(u.quot); OUT16(u.rem);
    uldiv_t w = uldiv(4000000000UL, 1000UL);
    OUT32(w.quot); OUT32(w.rem);
}
void main(void) {
    INIT();
    a(); b();
    FIN();
}
"#],
        &[0xFD, 0xFF, 0xFF, 0xFF, 0xCD, 0x37, 0, 0, 5, 0, 0, 0, 0xE6, 0x1B, 6, 0, 0x00, 0x09, 0x3D, 0x00, 0, 0, 0, 0],
    ),
];

/// Compila cada archivo a objeto y enlaza como `pyxpic link` (biblioteca, llamadas indirectas y duplicacion para la interrupcion).
fn linked(name: &str, files: &[&str]) -> pyxpic_pic14::Compiled {
    let o = options();
    let mut objects: Vec<_> = files.iter().enumerate().map(|(i, body)| pyxpic_c::compile_object(&format!("f{i}.c"), &source_of(body), &o).unwrap_or_else(|e| panic!("{name}: {e}"))).collect();
    loop {
        let defined: std::collections::BTreeSet<String> = objects.iter().flat_map(|x| x.exports.iter().map(|s| s.name.clone())).collect();
        let unresolved: std::collections::BTreeSet<String> = objects.iter().flat_map(|x| x.imports.iter().map(|s| s.name.clone())).filter(|n| !defined.contains(n)).collect();
        let have = objects.iter().map(|x| x.name.clone()).collect();
        let libs = pyxpic_c::library_objects(&unresolved, &have, &o).unwrap_or_else(|e| panic!("{name}: {e}"));
        if libs.is_empty() {
            break;
        }
        objects.extend(libs);
    }
    let mut module = pyxpic_ir::object::link(&objects).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    pyxpic_ir::indirect::resolve(&mut module).unwrap_or_else(|e| panic!("{name}: {e}"));
    pyxpic_ir::duplicate::duplicate_shared(&mut module);
    pyxpic_ir::opt::optimize(&mut module);
    pyxpic_pic14::compile(&module, &pyxpic_pic14::Options::default()).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// El `.hex` de XC8 para los mismos archivos.
fn xc8_image(xc8: &str, dfp: &str, name: &str, key: &str, files: &[&str]) -> Image {
    let dir = std::env::temp_dir().join(format!("pyxpic-c-xc8-{key}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let names: Vec<String> = (0..files.len()).map(|i| format!("f{i}.c")).collect();
    for (file, body) in names.iter().zip(files) {
        std::fs::write(dir.join(file), source_of(body)).unwrap();
    }
    let o = Command::new(xc8).current_dir(&dir).args(["-mcpu=16F887", &format!("-mdfp={dfp}")]).args(&names).args(["-o", "x.hex"]).output().unwrap();
    assert!(o.status.success(), "{name}: XC8 fallo:\n{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    let image = Image::from_intel_hex(&std::fs::read_to_string(dir.join("x.hex")).unwrap()).unwrap();
    std::fs::remove_dir_all(&dir).ok();
    image
}

#[test]
fn linked_programs_give_the_expected_bytes() {
    for (name, files, expected) in LINKED {
        assert_eq!(run(&linked(name, files).image, name), *expected, "{name}");
    }
}

#[test]
fn linked_programs_behave_like_the_xc8_build() {
    let (Ok(xc8), Ok(dfp)) = (std::env::var("PYXPIC_TEST_XC8_CC"), std::env::var("PYXPIC_TEST_XC8_DFP")) else {
        eprintln!("omitida: indica PYXPIC_TEST_XC8_CC y PYXPIC_TEST_XC8_DFP");
        return;
    };
    let mut differences = Vec::new();
    for (k, (name, files, _)) in LINKED.iter().enumerate() {
        let theirs = run(&xc8_image(&xc8, &dfp, name, &format!("l{k}"), files), name);
        let mine = run(&linked(name, files).image, name);
        if theirs != mine {
            differences.push(format!("{name}:\n  XC8:    {theirs:?}\n  PyxPic: {mine:?}"));
        } else {
            eprintln!("IGUAL {name}: {mine:?}");
        }
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

/// Una funcion que usan `main` y la interrupcion: con las mismas interrupciones forzadas, los dos compiladores emiten lo mismo.
const SHARED: &str = r#"
volatile uint8_t ticks;
volatile uint16_t en_isr;
static uint16_t triple(uint8_t x) { uint16_t r = 0; for (uint8_t i = 0; i < 3; i++) r += x; return r; }
void __interrupt() isr(void) {
    if (PIR1bits.TMR2IF) { PIR1bits.TMR2IF = 0; ticks++; en_isr += triple(ticks); }
}
void main(void) {
    INIT();
    uint8_t bien = 1;
    while (ticks < 3) { if (triple(200) != 600) bien = 0; }
    OUT(bien); OUT(ticks); OUT16(en_isr);
    FIN();
}
"#;

/// Como `run`, forzando tres interrupciones de Timer2 separadas `every` pasos.
fn run_with_interrupts(image: &Image, every: u32) -> Vec<u8> {
    let mut s = Sim::new(image);
    let (mut out, mut strobe, mut raised) = (Vec::new(), 0u8, 0);
    for step in 0..600_000u32 {
        s.step();
        let outputs_ready = s.read(0x87) & 1 == 0;
        if step % every == every - 1 && raised < 3 && outputs_ready {
            s.write(0x0C, 0x02);
            s.write(0x0B, 0x80);
            s.interrupt();
            raised += 1;
        }
        let c = s.read(0x07);
        if (c ^ strobe) & 1 != 0 {
            if outputs_ready {
                out.push(s.read(0x08));
            }
            strobe = c;
        }
        if s.read(0x06) & 1 != 0 && s.read(0x86) & 1 == 0 {
            return out;
        }
    }
    panic!("el programa no llego al final; emitio {out:?}");
}

#[test]
fn a_function_shared_with_the_interrupt_behaves_like_the_xc8_build() {
    // separaciones distintas para caer en puntos distintos de `triple`
    let every: Vec<u32> = (500..540).collect();
    let mine = linked("compartida", &[SHARED]).image;
    for &n in &every {
        assert_eq!(run_with_interrupts(&mine, n), [1, 3, 18, 0], "cada {n} pasos");
    }
    let (Ok(xc8), Ok(dfp)) = (std::env::var("PYXPIC_TEST_XC8_CC"), std::env::var("PYXPIC_TEST_XC8_DFP")) else { return };
    let theirs = xc8_image(&xc8, &dfp, "compartida", "irq", &[SHARED]);
    for &n in &every {
        assert_eq!(run_with_interrupts(&theirs, n), [1, 3, 18, 0], "XC8, cada {n} pasos");
    }
}

/// `<float.h>`, `<iso646.h>` y `<stdnoreturn.h>` existen y valen lo que en XC8.
#[test]
fn the_small_standard_headers_are_there() {
    let source = source_of(
        r#"
#include <float.h>
#include <iso646.h>
#include <stdnoreturn.h>
noreturn void stop(void) { for (;;) {} }
void main(void) {
    int a = 1, b = 0;
    PORTB = (FLT_DIG == 6 and FLT_MANT_DIG == 24 and DBL_MAX_10_EXP == 38) ? 0x55 : 0;
    if (a and not b) PORTB |= 0x0A;
    if (a bitand 1) PORTB ^= 0x01;
    stop();
}
"#,
    );
    pyxpic_c::compile_object("t.c", &source, &options()).expect("los encabezados deben compilar");
}

/// Los formatos de `snprintf` y `vsprintf` al ejecutar: ancho, relleno, `long`, `%s` y una funcion variadica definida en otro archivo. XC8 no la
/// compara: su `vsnprintf` completo no cabe en un 16F887 junto con tantos formatos.
#[test]
fn runtime_formats_work_across_files() {
    let files = [
        r#"
#include <stdio.h>
#include <stdarg.h>
char buf[32];
int fmt_into(char *out, const char *fmt, ...);
static void emite(void) { for (char *p = buf; *p; p++) OUT(*p); OUT(0); }
void main(void) {
    INIT();
    int n;
    snprintf(buf, 32, "%5d|%05d|%-4d|", 42, 42, 7); emite();
    char s[4] = "xyz";
    snprintf(buf, 32, "%c%s%%", 'A', s); emite();
    snprintf(buf, 32, "%ld %lu %lx", 100000L, 4000000000UL, 0xCAFEBABEUL); emite();
    snprintf(buf, 32, "%6s|%-6s|", s, s); emite();
    n = fmt_into(buf, "%d-%d-%s", 1, -2, s); emite(); OUT(n);
    n = snprintf(buf, 0, "ignorado %d", 5); OUT(n);
    FIN();
}
"#,
        r#"
#include <stdio.h>
#include <stdarg.h>
int fmt_into(char *out, const char *fmt, ...) {
    va_list ap;
    int r;
    va_start(ap, fmt);
    r = vsprintf(out, fmt, ap);
    va_end(ap);
    return r;
}
"#,
    ];
    let got = run(&linked("formatos", &files).image, "formatos");
    let want: &[u8] = b"   42|00042|7   |\x00Axyz%\x00100000 4000000000 cafebabe\x00   xyz|xyz   |\x001--2-xyz\x00\x08\x0a";
    assert_eq!(got, want);
}

/// strlcpy, strlcat, strnlen y stpcpy: XC8 las declara en <string.h> (con _GNU_SOURCE) pero su biblioteca no las trae, asi que no se comparan con XC8.
#[test]
fn bsd_string_functions_that_xc8_declares_but_does_not_have() {
    let files = [r#"
#define _GNU_SOURCE
#include <string.h>
char buf[24];
void main(void) {
    INIT();
    OUT16(strlcpy(buf, "hello world", 6)); OUT(buf[4]); OUT(buf[5]);
    strcpy(buf, "abc");
    OUT16(strlcat(buf, "defg", 6)); OUT(buf[4]); OUT(buf[5]);
    strcpy(buf, "abcdef");
    OUT(strnlen(buf, 4));
    char *e = stpcpy(buf, "xyz");
    OUT(e - buf);
    FIN();
}
"#];
    let got = run(&linked("bsd", &files).image, "bsd");
    assert_eq!(got, [11, 0, b'o', 0, 7, 0, b'e', 0, 4, 3]);
}
