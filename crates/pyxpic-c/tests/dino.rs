//! `examples/c/dino.c` jugado en el simulador: LCD por I2C, interrupcion de Timer2, botones y EEPROM. Con XC8 (`PYXPIC_TEST_XC8_CC` y
//! `PYXPIC_TEST_XC8_DFP`) la pantalla tiene que ser la misma que la del `.hex` de XC8 despues de cada tick.

use std::path::PathBuf;
use std::process::Command;

use pyxpic_c::{compile, Options};
use pyxpic_device::DevicePack;
use pyxpic_pic14::sim::Sim;
use pyxpic_pic14::Image;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn source() -> String {
    std::fs::read_to_string(root().join("examples/c/dino.c")).unwrap()
}

fn ours() -> Image {
    let pack = DevicePack::load(&root().join("devices/pic16f887")).unwrap();
    let options = Options { device: Some(pack.device.name.clone()), device_headers: pack.c_headers.clone(), eeprom_bytes: 256, program_words: 8192, ..Options::default() };
    let r = compile("dino.c", &source(), &options);
    assert!(!r.has_errors(), "{:?}", r.diagnostics);
    let mut module = r.module.unwrap();
    pyxpic_ir::opt::optimize(&mut module);
    pyxpic_pic14::compile(&module, &pyxpic_pic14::Options::default()).unwrap_or_else(|e| panic!("{e}")).image
}

/// Lo que muestra el HD44780 segun los bytes que recibio el PCF8574 (RS = P0, E = P2, datos en P4..P7).
struct Lcd {
    ddram: [u8; 128],
    at: usize,
    cgram: bool,
    four_bits: bool,
    high: Option<u8>,
    last: u8,
    seen: usize,
}

impl Lcd {
    fn feed(&mut self, bytes: &[u8]) {
        for &b in &bytes[self.seen..] {
            if self.last & 4 != 0 && b & 4 == 0 {
                let (n, rs) = (self.last >> 4, self.last & 1);
                if !self.four_bits {
                    self.four_bits = n == 2;
                } else if let Some(high) = self.high.take() {
                    self.byte(high << 4 | n, rs != 0);
                } else {
                    self.high = Some(n);
                }
            }
            self.last = b;
        }
        self.seen = bytes.len();
    }
    fn byte(&mut self, v: u8, data: bool) {
        if data {
            if !self.cgram {
                self.ddram[self.at & 127] = v;
                self.at += 1;
            }
        } else if v & 0x80 != 0 {
            self.at = usize::from(v & 0x7F);
            self.cgram = false;
        } else if v & 0x40 != 0 {
            self.cgram = true;
        } else if v == 1 {
            self.ddram = [32; 128];
            (self.at, self.cgram) = (0, false);
        }
    }
    fn screen(&self) -> String {
        let line = |start: usize| -> String {
            self.ddram[start..start + 16]
                .iter()
                .map(|&c| match c {
                    1 | 2 => 'D',
                    3 => 'd',
                    4 => 'Y',
                    5 | 6 => 'v',
                    7 => '_',
                    c => char::from(c),
                })
                .collect()
        };
        format!("|{}|{}|", line(0), line(64))
    }
}

/// Los botones pulsados (bits de PORTB) durante el tick `n`.
fn buttons(n: usize) -> u8 {
    match n {
        5..=11 => 4,                                     // iniciar
        _ if (12..=330).contains(&n) && n % 47 < 8 => 1, // saltar de vez en cuando
        _ if (150..=170).contains(&n) => 2,              // agacharse
        340..=346 => 4,                                  // pausa o reinicio
        370..=376 => 4,
        700..=706 => 8, // menu
        _ => 0,
    }
}

/// Corre el programa tick a tick (la interrupcion se fuerza: el simulador no la genera) y anota la pantalla despues de cada uno.
fn play(image: &Image) -> (Vec<String>, [u8; 2]) {
    let mut s = Sim::new(image);
    s.i2c.slaves.push(0x27);
    s.write(0x06, 0x0F);
    let mut lcd = Lcd { ddram: [32; 128], at: 0, cgram: false, four_bits: false, high: None, last: 0, seen: 0 };
    let run = |s: &mut Sim, cycles: u64| {
        let end = s.cycles + cycles;
        while s.cycles < end {
            s.step();
        }
    };
    run(&mut s, 1_500_000); // arranque: 200 ms de espera del LCD, la inicializacion y el titulo
    let mut screens = Vec::new();
    for n in 0..720 {
        s.write(0x06, !buttons(n) & 0x0F);
        assert_eq!(s.read(0x0B) & 0xC0, 0xC0, "tick {n}: GIE y PEIE encendidos");
        let flags = s.read(0x0C);
        s.write(0x0C, flags | 0x02);
        s.interrupt();
        run(&mut s, 300_000); // 150 ms: de sobra para redibujar las 32 celdas
        lcd.feed(&s.i2c.received_by(0x27));
        screens.push(lcd.screen());
    }
    assert!(s.eeprom_violations.is_empty(), "{:?}", s.eeprom_violations);
    (screens, [s.eeprom[0], s.eeprom[1]])
}

#[test]
fn the_dino_game_plays_and_matches_the_xc8_build() {
    let (screens, eeprom) = play(&ours());
    assert_eq!(screens[0], "|DINO  REC:0000  |RB2: Iniciar   D|");
    assert!(screens.iter().any(|s| s.contains("P:0001")), "nunca puntuo");
    assert!(screens.iter().any(|s| s.starts_with("|FIN P:")), "nunca termino la partida");
    assert!(screens[719].starts_with("|DINO  REC:"), "el menu: {}", screens[719]);
    let record = u16::from(eeprom[0]) | u16::from(eeprom[1]) << 8;
    assert!(record > 0 && record < 9999, "record guardado {record}");

    let (Ok(xc8), Ok(dfp)) = (std::env::var("PYXPIC_TEST_XC8_CC"), std::env::var("PYXPIC_TEST_XC8_DFP")) else {
        eprintln!("comparacion con XC8 omitida");
        return;
    };
    let dir = std::env::temp_dir().join(format!("pyxpic-dino-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("dino.c"), source()).unwrap();
    let o = Command::new(&xc8).current_dir(&dir).args(["-mcpu=16F887", &format!("-mdfp={dfp}"), "dino.c", "-o", "x.hex"]).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stdout));
    let (theirs, their_eeprom) = play(&Image::from_intel_hex(&std::fs::read_to_string(dir.join("x.hex")).unwrap()).unwrap());
    if let Some(n) = (0..screens.len()).find(|&n| screens[n] != theirs[n]) {
        panic!("tick {n}:\n  XC8    {}\n  PyxPic {}", theirs[n], screens[n]);
    }
    assert_eq!(eeprom, their_eeprom);
    let mut distinct = screens.clone();
    distinct.dedup();
    eprintln!("{} ticks y {} pantallas distintas iguales que XC8; record {record}", screens.len(), distinct.len());
}
