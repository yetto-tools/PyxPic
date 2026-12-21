//! La capa digital de los puertos: qué lee el programa en `PORTx`, los pull-ups débiles, `ANSEL`, la interrupción externa `INT` y la de cambio en `PORTB` (DS40001291H capítulo 3 y 15).
//!
//! - **Lectura** (3.1, 3.3): `PORTx` devuelve el nivel de los **pines**, no el latch; escribirlo escribe el latch. Como las instrucciones de lectura-modificación-escritura leen el puerto,
//!   `BSF PORTB,n` con un pin de salida cargado por fuera copia en el latch lo que el pin vale de verdad (el problema clásico). Un pin con `ANSx` = 1 **lee siempre 0**, también si es salida.
//! - **Nivel del pin**: salida (`TRIS` = 0) → el latch; entrada → lo que impulsa el exterior ([`crate::lines::Lines::drive_pin`]), o el **pull-up débil** (PORTB con `RBPU` = 0 y `WPUBx` = 1,
//!   apagado solo si el pin es salida) o, sin nada, flotante: se lee 0 y se avisa una vez, porque el valor real es indeterminado.
//! - **INT** (RB0): `INTF` sube con el flanco que elige `INTEDG`; se vigilan los flancos de la señal externa dentro de cada ciclo, no solo el nivel al final.
//! - **Cambio en PORTB**: con `IOCBx` = 1 y el pin como entrada, se compara el valor presente con el que quedó en la última lectura (o escritura) de `PORTB`; mientras haya diferencia
//!   `RBIF` se vuelve a levantar (borrarla antes de leer o escribir `PORTB` no sirve, 3.4.3). Despierta del sueño.
//!
//! No modelado (se avisa en `docs/simulador-lagunas.md`, L29): los pines que un periférico toma (TX, CCP, SDO...) siguen leyendo el latch aquí; contención entre el chip y el exterior;
//! nivel eléctrico (VIH/VIL) — es digital puro hasta el modelo analógico de pines (M3); T0CKI y T1CKI.

use pyxpic_device::DevicePack;

use crate::bus::{Bus, Path, ResetKind};
use crate::lines::{pin_index, port_letter, Lines};
use crate::periph::{raise, Peripheral, TickCx};
use crate::time::SimTime;

type BitRef = (u16, u8);
type Wave = Vec<Vec<(SimTime, Option<bool>)>>;

struct PinDef {
    name: String,
    port: usize,
    bit: u8,
    an: Option<BitRef>,
    wpu: Option<BitRef>,
    input_only: bool,
}

pub struct Ports {
    port_addr: [Option<u16>; 5],
    tris_addr: [Option<u16>; 5],
    pins: Vec<PinDef>,
    rbpu: Option<BitRef>,
    /// Baseline (PIC10F2xx): el GPIO es el puerto 0; `GPPU` (activo en 0) pone los pull-ups de GP0, GP1 y GP3 y `GPWU` (activo en 0) despierta del sueño con un cambio en ellos.
    baseline: bool,
    gppu: Option<BitRef>,
    gpwu: Option<BitRef>,
    /// El puerto con cambio de nivel: PORTB (1) o el GPIO del baseline (0).
    ioc_port: usize,
    intedg: Option<BitRef>,
    /// Hay registro `WPUB` (si no, el pull-up de PORTB lo decide solo `RBPU`, como en el PIC16F628A).
    has_wpub: bool,
    /// Máscara de los pines de PORTB con cambio de nivel (`IOCB`), o `None` si es fija en RB<7:4>.
    iocb_addr: Option<u16>,
    snap: Vec<u8>,
    /// Las direcciones que la capa lee de verdad (puertos, TRIS, ANSEL, WPUB, OPTION_REG, IOCB): solo esas se copian en cada ciclo.
    watch: Vec<u16>,
    prev_snap: Vec<u8>,
    /// La hora del último flanco de cualquier guion externo.
    ext_last: SimTime,
    /// Ya se calcularon los niveles de salida y de pin al menos una vez.
    primed: bool,
    /// Hay diferencia entre PORTB y su última lectura en los pines vigilados: `RBIF` se vuelve a levantar cada ciclo.
    mismatch: bool,
    ext: Wave,
    /// Lo que ven las funciones de entrada de periférico (INT) cuando su buffer difiere del de puerto.
    ext_periph: Wave,
    owner: [[Option<bool>; 8]; 5],
    hiz: [[bool; 8]; 5],
    bus: [[Option<bool>; 8]; 5],
    /// Los dueños que se vieron en el último cálculo completo (para saber si alguno cambió).
    owner_seen: [[Option<bool>; 8]; 5],
    hiz_seen: [[bool; 8]; 5],
    bus_seen: [[Option<bool>; 8]; 5],
    sense: [[Option<bool>; 8]; 5],
    ver: u64,
    last_b: Option<u8>,
    last_t: SimTime,
    out_last: Vec<Option<bool>>,
    float_reads: Vec<usize>,
    said: Vec<usize>,
    notes: Vec<String>,
}

impl Ports {
    pub fn new(bus: &Bus, pack: &DevicePack) -> Option<Ports> {
        let letters = ['A', 'B', 'C', 'D', 'E'];
        let mut port_addr = letters.map(|l| bus.addr_of(&format!("PORT{l}")));
        let mut tris_addr = letters.map(|l| bus.addr_of(&format!("TRIS{l}")));
        let baseline = port_addr[0].is_none() && bus.addr_of("GPIO").is_some();
        if baseline {
            port_addr[0] = bus.addr_of("GPIO");
            tris_addr[0] = bus.addr_of("TRISIO");
        }
        port_addr[0]?;
        let package = pack.pins.packages.first()?;
        let mut pins = Vec::new();
        for p in &package.pins {
            let (Some(port), Some(bit)) = (p.port.as_deref(), p.bit) else { continue };
            let idx = (port_letter(port)? as u8).checked_sub(b'A')? as usize;
            if idx > 4 || port_addr[idx].is_none() {
                continue;
            }
            let an = p.functions.iter().find_map(|f| f.strip_prefix("AN")?.parse::<u32>().ok()).and_then(|n| bus.bit_of(&format!("ANS{n}")));
            pins.push(PinDef { name: p.name.clone(), port: idx, bit: bit as u8, an, wpu: p.weak_pullup.as_deref().and_then(|n| bus.bit_of(n)), input_only: p.input_only });
        }
        let mut watch: Vec<u16> = port_addr.iter().chain(tris_addr.iter()).flatten().copied().collect();
        watch.extend(bus.addr_of("IOCB"));
        watch.extend(bus.bit_of("RBPU").map(|b| b.0));
        watch.extend(bus.bit_of("GPPU").map(|b| b.0));
        watch.extend(bus.bit_of("GPWU").map(|b| b.0));
        watch.extend(bus.bit_of("INTEDG").map(|b| b.0));
        for p in &pins {
            watch.extend(p.an.map(|b| b.0));
            watch.extend(p.wpu.map(|b| b.0));
        }
        watch.sort_unstable();
        watch.dedup();
        Some(Ports {
            watch,
            prev_snap: vec![0; bus.size()],
            ext_last: SimTime::ZERO,
            primed: false,
            mismatch: false,
            port_addr,
            tris_addr,
            pins,
            rbpu: bus.bit_of("RBPU"),
            baseline,
            gppu: bus.bit_of("GPPU"),
            gpwu: bus.bit_of("GPWU"),
            ioc_port: if baseline { 0 } else { 1 },
            intedg: bus.bit_of("INTEDG"),
            has_wpub: bus.addr_of("WPUB").is_some(),
            iocb_addr: bus.addr_of("IOCB"),
            snap: vec![0; bus.size()],
            ext: Vec::new(),
            ext_periph: Vec::new(),
            owner: [[None; 8]; 5],
            hiz: [[false; 8]; 5],
            bus: [[None; 8]; 5],
            owner_seen: [[None; 8]; 5],
            hiz_seen: [[false; 8]; 5],
            bus_seen: [[None; 8]; 5],
            sense: [[None; 8]; 5],
            ver: u64::MAX,
            last_b: None,
            last_t: SimTime::ZERO,
            out_last: vec![None; 40],
            float_reads: Vec::new(),
            said: Vec::new(),
            notes: Vec::new(),
        })
    }

    fn refresh(&mut self, bus: &Bus) {
        for &a in &self.watch {
            self.snap[usize::from(a)] = bus.peek(a);
        }
    }

    fn sync_wave(&mut self, lines: &Lines) {
        self.owner = lines.owner;
        self.hiz = lines.hiz;
        self.bus = lines.bus_level;
        if lines.pin_ver != self.ver {
            self.ver = lines.pin_ver;
            self.ext = lines.pin_inputs().to_vec();
            self.ext_periph = lines.pin_periph_inputs().to_vec();
            self.ext_last = self.ext.iter().filter_map(|w| w.last().map(|e| e.0)).max().unwrap_or(SimTime::ZERO);
            self.primed = false;
        }
    }

    fn bitv(&self, (a, b): BitRef) -> bool {
        self.snap.get(usize::from(a)).is_some_and(|v| v >> b & 1 != 0)
    }

    fn tris(&self, p: &PinDef) -> bool {
        p.input_only || self.tris_addr[p.port].is_none_or(|a| self.snap[usize::from(a)] >> p.bit & 1 != 0)
    }

    fn latch(&self, p: &PinDef) -> bool {
        self.port_addr[p.port].is_some_and(|a| self.snap[usize::from(a)] >> p.bit & 1 != 0)
    }

    fn pullup(&self, p: &PinDef) -> bool {
        if self.baseline {
            // GP2 no tiene pull-up débil (DS40001239 tabla 4-1)
            return p.port == 0 && p.bit != 2 && self.gppu.is_some_and(|g| !self.bitv(g));
        }
        if p.port != 1 || self.rbpu.is_none_or(|r| self.bitv(r)) {
            return false;
        }
        match p.wpu {
            Some(w) => self.bitv(w),
            None => !self.has_wpub, // PIC16F628A: todo PORTB por RBPU
        }
    }

    /// El nivel del pin a la hora `t` (`None` = flotante).
    fn resolve(&self, p: &PinDef, t: SimTime) -> Option<bool> {
        if let Some(l) = self.bus[p.port][usize::from(p.bit)] {
            return Some(l); // un bus de colector abierto (I2C): el nivel real del cable
        }
        let hiz = self.hiz[p.port][usize::from(p.bit)];
        if let (false, Some(l)) = (hiz, self.owner[p.port][usize::from(p.bit)]) {
            // un periférico maneja el pin: el nivel que fija, o la tensión que el circuito le deja si lo publica (carga, contienda)
            return Some(self.sense[p.port][usize::from(p.bit)].unwrap_or(l));
        }
        if !hiz && !self.tris(p) {
            return Some(self.sense[p.port][usize::from(p.bit)].unwrap_or_else(|| self.latch(p)));
        }
        match Lines::ext_at(&self.ext, p.port * 8 + usize::from(p.bit), t) {
            Some(l) => Some(l),
            None if self.pullup(p) => Some(true),
            None => None,
        }
    }

    /// Lo que lee el programa en ese pin: 0 si es analógico, si no el nivel (flotante lee 0).
    fn read_bit(&self, p: &PinDef, t: SimTime) -> (bool, bool) {
        if p.an.is_some_and(|a| self.bitv(a)) {
            return (false, false);
        }
        match self.resolve(p, t) {
            Some(l) => (l, false),
            None => (false, true),
        }
    }

    fn compose(&self, port: usize, t: SimTime, floating: &mut Vec<usize>) -> (u8, u8) {
        let (mut v, mut mask) = (0u8, 0u8);
        for (i, p) in self.pins.iter().enumerate().filter(|(_, p)| p.port == port) {
            let (l, fl) = self.read_bit(p, t);
            if fl {
                floating.push(i);
            }
            v |= (l as u8) << p.bit;
            mask |= 1 << p.bit;
        }
        (v, mask)
    }

    /// Los pines de PORTB que vigila el cambio de nivel: `IOCBx` = 1 y entrada (en el 16F628A, RB<7:4> siempre).
    fn ioc_mask(&self) -> u8 {
        let base = match self.iocb_addr {
            Some(a) => self.snap[usize::from(a)],
            None => 0xF0,
        };
        if self.baseline {
            // GP0, GP1 y GP3 como entradas, con GPWU = 0
            let on = self.gpwu.is_some_and(|g| !self.bitv(g));
            let mut m = 0u8;
            for p in self.pins.iter().filter(|p| p.port == 0 && p.bit != 2) {
                if self.tris(p) {
                    m |= 1 << p.bit;
                }
            }
            return if on { m } else { 0 };
        }
        let mut inputs = 0u8;
        for p in self.pins.iter().filter(|p| p.port == 1) {
            if self.tris(p) {
                inputs |= 1 << p.bit;
            }
        }
        base & inputs
    }

    fn run(&mut self, cx: &mut TickCx) {
        self.refresh(cx.bus);
        let owner_changed = self.owner_seen != cx.lines.owner || self.hiz_seen != cx.lines.hiz || self.bus_seen != cx.lines.bus_level || self.sense != cx.lines.sense;
        self.owner_seen = cx.lines.owner;
        self.hiz_seen = cx.lines.hiz;
        self.bus_seen = cx.lines.bus_level;
        self.sense = cx.lines.sense;
        self.sync_wave(cx.lines);
        let t = cx.t_end;
        for n in std::mem::take(&mut self.notes) {
            cx.warn.push(n);
        }
        for i in std::mem::take(&mut self.float_reads) {
            if !self.said.contains(&i) && cx.warn.len() < 200 {
                self.said.push(i);
                cx.warn.push(format!("{} leído como entrada flotante (sin señal ni pull-up): el valor real es indeterminado, se lee 0", self.pins[i].name));
            }
        }
        // sin cambios en los registros ni señales externas en este ciclo, los niveles de pin y las salidas siguen igual: solo se vigila INT y el cambio de nivel
        let regs_changed = self.watch.iter().any(|&a| self.snap[usize::from(a)] != self.prev_snap[usize::from(a)]);
        let quiet = self.primed && !regs_changed && !owner_changed && self.ext_last <= self.last_t;
        if regs_changed {
            self.prev_snap.copy_from_slice(&self.snap);
        }
        if quiet {
            if self.mismatch {
                raise(cx, "RBIF");
                if self.baseline {
                    cx.req.pin_wake = true;
                }
            }
            self.last_t = t;
            return;
        }
        self.primed = true;
        // niveles y salidas
        if cx.lines.pin_out.len() < 40 {
            cx.lines.pin_out.resize(40, Vec::new());
        }
        for i in 0..self.pins.len() {
            let p = &self.pins[i];
            let hiz = self.hiz[p.port][usize::from(p.bit)];
            let driven = if self.bus[p.port][usize::from(p.bit)].is_some() {
                None
            } else if hiz {
                None
            } else {
                self.owner[p.port][usize::from(p.bit)].or_else(|| (!self.tris(p)).then(|| self.latch(p)))
            };
            let idx = pin_index((b'A' + p.port as u8) as char, p.bit);
            // un pin de periférico publica sus flancos con su hora exacta (Lines::emit); aquí solo se anotan los del puerto
            let owned = self.owner[p.port][usize::from(p.bit)].is_some() || self.bus[p.port][usize::from(p.bit)].is_some();
            let last = cx.lines.pin_out[idx].last().map(|e| e.1).unwrap_or(None);
            if !owned && last != driven {
                cx.lines.pin_out[idx].push((t, driven));
            }
            self.out_last[idx] = driven;
            cx.lines.pin_now[p.port][usize::from(p.bit)] = self.resolve(p, t).unwrap_or(false);
            cx.lines.weak_pullup[p.port][usize::from(p.bit)] = self.pullup(p);
        }
        // INT: flancos de RB0 dentro del ciclo
        if let Some(rb0) = self.pins.iter().position(|p| p.port == 1 && p.bit == 0).filter(|_| !self.baseline) {
            let rising = self.intedg.is_some_and(|b| self.bitv(b));
            let p = &self.pins[rb0];
            let from = self.last_t;
            // INT es una entrada Schmitt: si el circuito publica su propio nivel para ella, vale ese (RB0 como puerto es TTL)
            let own = self.ext_periph.get(8).is_some_and(|w| !w.is_empty());
            let wave = if own { &self.ext_periph } else { &self.ext };
            let mut times: Vec<SimTime> = wave.get(1 * 8).map(|w| w.iter().filter(|e| e.0 > from && e.0 <= t).map(|e| e.0).collect()).unwrap_or_default();
            times.push(t);
            let level = |me: &Self, at: SimTime| if own { Lines::ext_at(&me.ext_periph, 8, at).unwrap_or(false) } else { me.read_bit(p, at).0 };
            let mut prev = level(self, from);
            for at in times {
                let now = level(self, at);
                if now != prev && now == rising {
                    raise(cx, "INTF");
                }
                prev = now;
            }
        }
        // cambio de nivel de PORTB
        let mut fl = Vec::new();
        let (now_b, _) = self.compose(self.ioc_port, t, &mut fl);
        let last = *self.last_b.get_or_insert(now_b);
        self.mismatch = (now_b ^ last) & self.ioc_mask() != 0;
        if self.mismatch {
            raise(cx, "RBIF");
            if self.baseline {
                cx.req.pin_wake = true;
            }
        }
        self.last_t = t;
    }
}

impl Peripheral for Ports {
    fn sync(&mut self, bus: &Bus, lines: &Lines) {
        self.refresh(bus);
        self.sense = lines.sense;
        self.sync_wave(lines);
    }

    fn on_read(&mut self, addr: u16, path: Path, t: SimTime, value: u8) -> u8 {
        let Some(port) = self.port_addr.iter().position(|a| *a == Some(addr)) else { return value };
        let mut floating = Vec::new();
        let (v, mask) = self.compose(port, t, &mut floating);
        if path != Path::Debugger {
            self.float_reads.extend(floating);
            if port == self.ioc_port {
                self.last_b = Some(v);
                self.primed = false;
            }
        }
        value & !mask | v
    }

    fn on_write(&mut self, addr: u16, _old: u8, _new: u8, _path: Path, t: SimTime) {
        // escribir PORTB lee los pines (lectura-modificación-escritura) y termina la diferencia pendiente
        if self.port_addr[self.ioc_port] == Some(addr) {
            let mut fl = Vec::new();
            self.last_b = Some(self.compose(self.ioc_port, t, &mut fl).0);
            self.primed = false;
        }
    }

    fn tick(&mut self, cx: &mut TickCx) {
        self.run(cx);
    }

    fn tick_asleep(&mut self, cx: &mut TickCx) {
        self.run(cx);
    }

    fn reset(&mut self, _kind: ResetKind) {
        self.last_b = None;
        self.out_last.iter_mut().for_each(|o| *o = None);
    }
}
