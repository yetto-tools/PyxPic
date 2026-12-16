//! Comparación diferencial: el núcleo nuevo (`pyxpic-sim`, escrito aparte) contra el simulador viejo (`pyxpic-pic14::sim`, congelado como referencia).
//!
//! 1. El decodificador: las 16384 palabras de 14 bits decodifican igual (o las dos dicen «no es instrucción»).
//! 2. Ejecución en paralelo de programas al azar, instrucción a instrucción: W, PC, ciclos, STATUS y toda la RAM de usuario deben coincidir.
//!
//! Hay diferencias **deliberadas**, donde el silicio hace algo que el simulador viejo no hace; en esos pasos se compara solo lo que el silicio
//! y el viejo comparten y se sincroniza el estado (se cuentan y se muestran):
//!   - destino STATUS (TO y PD de solo lectura; ganan las banderas de la instrucción): DS40001291H p.30;
//!   - una dirección sin registro ni RAM (el viejo la trata como RAM, el silicio lee 0 y no guarda) o con máscaras de acceso (bits de solo lectura,
//!     no implementados) que el viejo no conoce: las `Peripherals` y el acceso por bit son del núcleo nuevo.
//! Los directos que verifican esas diferencias están en `pyxpic-sim` (`core::midrange14::tests`).

use std::path::PathBuf;

use pyxpic_device::{DevicePack, SimRegisters};
use pyxpic_pic14::hex::Image;
use pyxpic_pic14::isa::Inst;
use pyxpic_pic14::sim::Sim;
use pyxpic_sim::core::midrange14::{decode, Cpu, Op, STATUS};
use pyxpic_sim::{Bus, Fill, NoPeripherals, ResetKind};

fn devices() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices")
}

struct SplitMix(u64);
impl SplitMix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

#[test]
fn every_14_bit_word_decodes_the_same_in_both_implementations() {
    let mut differences = Vec::new();
    for w in 0u16..0x4000 {
        let old = Inst::decode(w).map(|i| format!("{i:?}"));
        let new = match decode(w) {
            Op::Invalid => None,
            op => Some(format!("{op:?}")),
        };
        if old != new {
            differences.push((w, old, new));
        }
    }
    assert!(differences.is_empty(), "{} palabras decodifican distinto, p. ej. {:?}", differences.len(), &differences[..differences.len().min(5)]);
}

struct Rig {
    old: Sim,
    cpu: Cpu,
    bus: Bus,
}

fn rig(chip: &str, words: &[u16]) -> Rig {
    let dir = devices().join(chip);
    let pack = DevicePack::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let sim = SimRegisters::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let mut bus = Bus::build(&pack, &sim).unwrap_or_else(|e| panic!("{e}"));
    let mut cpu = Cpu::new(pack.memory.program.words as usize);
    cpu.load(0, words);
    cpu.reset(&mut bus, ResetKind::Por, Fill::Zero);
    let mut img = Image::new();
    img.extend(0, words).unwrap();
    let mut old = Sim::new(&img);
    old.core_only = true;
    Rig { old, cpu, bus }
}

/// La dirección de datos que alcanza el operando `f` de la instrucción, según el estado del simulador viejo (antes de ejecutar).
fn target(old: &Sim, op: Op) -> Option<u16> {
    use Op::*;
    let f = match op {
        Addwf(f, _)
        | Andwf(f, _)
        | Comf(f, _)
        | Decf(f, _)
        | Decfsz(f, _)
        | Incf(f, _)
        | Incfsz(f, _)
        | Iorwf(f, _)
        | Movf(f, _)
        | Rlf(f, _)
        | Rrf(f, _)
        | Subwf(f, _)
        | Swapf(f, _)
        | Xorwf(f, _)
        | Clrf(f)
        | Movwf(f)
        | Bcf(f, _)
        | Bsf(f, _)
        | Btfsc(f, _)
        | Btfss(f, _) => f,
        _ => return None,
    };
    let st = old.read(STATUS as usize);
    Some(if f == 0 { ((st as u16 >> 7) & 1) << 8 | old.read(4) as u16 } else { ((st as u16 >> 5) & 3) << 7 | f as u16 })
}

fn op_is_indirect(op: Op) -> bool {
    use Op::*;
    matches!(
        op,
        Addwf(0, _)
            | Andwf(0, _)
            | Comf(0, _)
            | Decf(0, _)
            | Decfsz(0, _)
            | Incf(0, _)
            | Incfsz(0, _)
            | Iorwf(0, _)
            | Movf(0, _)
            | Rlf(0, _)
            | Rrf(0, _)
            | Subwf(0, _)
            | Swapf(0, _)
            | Xorwf(0, _)
            | Clrf(0)
            | Movwf(0)
            | Bcf(0, _)
            | Bsf(0, _)
            | Btfsc(0, _)
            | Btfss(0, _)
    )
}

/// ¿El paso toca algo en lo que el viejo y el silicio coinciden? Solo RAM de usuario y los registros del núcleo.
fn comparable(bus: &Bus, addr: u16) -> bool {
    if addr & 0x7F == 0 {
        return true; // INDF sobre INDF: los dos leen 0 y no escriben
    }
    matches!(bus.name_of(addr), Some("GPR" | "PCL" | "FSR" | "PCLATH" | "INTCON"))
}

fn resync(r: &mut Rig) {
    r.cpu.w = r.old.w;
    r.cpu.pc = r.old.pc;
    r.cpu.cycles = r.old.cycles;
    for a in 0..r.bus.size() as u16 {
        if a & 0x7F == 0x0A {
            continue; // PCLATH: el `read` del viejo está atrasado (ver `mismatch`); el nuevo conserva el suyo
        }
        r.bus.poke(a, r.old.read(a as usize));
    }
}

fn mismatch(r: &Rig) -> Option<String> {
    if r.cpu.w != r.old.w {
        return Some(format!("W: nuevo {:#04x}, viejo {:#04x}", r.cpu.w, r.old.w));
    }
    if r.cpu.pc != r.old.pc {
        return Some(format!("PC: nuevo {:#06x}, viejo {:#06x}", r.cpu.pc, r.old.pc));
    }
    if r.cpu.cycles != r.old.cycles {
        return Some(format!("ciclos: nuevo {}, viejo {}", r.cpu.cycles, r.old.cycles));
    }
    for a in 0..r.bus.size() as u16 {
        let name = r.bus.name_of(a);
        // PCLATH no se compara: el viejo lo guarda en un campo privado y su `read(0x0A)` devuelve un valor atrasado; sus efectos se ven en el PC
        if matches!(name, Some("GPR" | "PCL" | "STATUS" | "FSR" | "INTCON")) {
            let (n, o) = (r.bus.peek(a), r.old.read(a as usize));
            // PCL se compara por el PC; STATUS: TO y PD solo difieren en los pasos sincronizados
            if name != Some("PCL") && n != o {
                return Some(format!("{:?} @{a:#05x}: nuevo {n:#04x}, viejo {o:#04x}", name.unwrap()));
            }
        }
    }
    None
}

/// Una instrucción de bytes con `f` entre las direcciones del núcleo y la RAM de usuario (así el programa no se pierde en SFR de periféricos).
fn random_word(rng: &mut SplitMix) -> u16 {
    loop {
        let mut w = rng.below(0x4000) as u16;
        if rng.below(100) < 70 {
            // la mayoría de las instrucciones tocan un registro conocido
            let f = match rng.below(10) {
                0 => 0x00,
                1 => 0x04,
                2 => 0x0A,
                3 => 0x0B,
                4 => 0x03, // STATUS: la mayoría de las veces a través de BCF/BSF de RP0, RP1 o IRP
                _ => 0x20 + rng.below(0x60) as u16,
            };
            w = (w & !0x7F) | f;
        }
        if Inst::decode(w).is_some() {
            return w;
        }
    }
}

fn fuzz(chip: &str, seeds: std::ops::Range<u64>, steps: usize) -> (u64, u64, std::collections::BTreeSet<String>) {
    let (mut compared, mut synced) = (0u64, 0u64);
    let mut seen = std::collections::BTreeSet::new();
    let mut stopped = 0u64;
    for seed in seeds {
        let mut rng = SplitMix(seed);
        // toda la flash con instrucciones al azar: así el programa no se queda ejecutando flash borrada (ADDLW 0xFF)
        let words: Vec<u16> = (0..8192).map(|_| random_word(&mut rng)).collect();
        let mut r = rig(chip, &words);
        for step in 0..steps {
            if r.old.halted || r.cpu.halted {
                break;
            }
            let op = decode(r.old_word());
            seen.insert(format!("{op:?}").split('(').next().unwrap().to_string());
            let t = target(&r.old, op);
            // INDF apuntando a PCL o PCLATH: el silicio salta / cambia la página; el viejo escribe el byte en su RAM y no hace ni una cosa ni la otra
            // (es el defecto de los accesos indirectos que sin querer saltaban los efectos). Su PC y PCLATH no se pueden sincronizar: se termina la semilla.
            if op_is_indirect(op) && t.is_some_and(|a| matches!(r.bus.canonical(a), Some(0x02 | 0x0A))) {
                stopped += 1;
                break;
            }
            let to_status = t.is_some_and(|a| r.bus.canonical(a) == Some(STATUS) && !matches!(op, Op::Btfsc(..) | Op::Btfss(..)));
            let odd_target = t.is_some_and(|a| !comparable(&r.bus, a) && r.bus.canonical(a) != Some(STATUS));
            r.old.step();
            r.cpu.step(&mut r.bus, &mut NoPeripherals);
            if to_status || odd_target {
                resync(&mut r);
                synced += 1;
                continue;
            }
            if let Some(m) = mismatch(&r) {
                panic!("{chip} semilla {seed} paso {step}: {op:?} en PC viejo→{:#06x}: {m}", r.old.pc);
            }
            compared += 1;
        }
    }
    println!("{stopped} semillas terminadas por INDF sobre PCL/PCLATH (diferencia deliberada)");
    (compared, synced, seen)
}

impl Rig {
    fn old_word(&self) -> u16 {
        // el viejo no expone su flash: se lee de la copia del núcleo nuevo, que cargó las mismas palabras
        self.cpu.fetch_word(self.old.pc)
    }
}

#[test]
fn random_programs_run_in_lockstep_on_the_pic16f887() {
    let (compared, synced, seen) = fuzz("pic16f887", 0..60, 1500);
    println!("PIC16F887: {compared} pasos comparados, {synced} sincronizados por diferencias deliberadas, {} instrucciones distintas", seen.len());
    assert!(compared > 20_000, "pocos pasos comparados: {compared}");
    // la prueba solo vale si ejecuta de todo: las 35 instrucciones salvo SLEEP/CLRWDT (que paran o limpian) deben aparecer
    assert!(seen.len() >= 30, "poca variedad de instrucciones ejecutadas: {seen:?}");
}
