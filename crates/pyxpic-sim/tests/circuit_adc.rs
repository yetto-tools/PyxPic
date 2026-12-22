//! M3o: fidelidad analógica del ADC. El condensador de muestreo (CHOLD) detrás de RIC + RSS lo integra la red física cuando el interruptor está cerrado sobre un pin del montaje:
//! carga residual del canal anterior, impedancia de la fuente, condensadores externos con su carga, entradas flotantes, referencias externas y VDD con rizado.
use std::path::PathBuf;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_sim::circuit::{CircuitBuilder, CircuitSim, DiagKind, NetId, Part, GND};
use pyxpic_sim::time::SimTime;

const US: u64 = 1_000_000;
const MS: u64 = 1_000_000_000;

struct Chip {
    pack: DevicePack,
    sim: SimRegisters,
    el: ElectricalSpec,
}

fn chip() -> Chip {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887");
    Chip { pack: DevicePack::load(&dir).unwrap(), sim: SimRegisters::load(&dir).unwrap(), el: ElectricalSpec::load(&dir).unwrap() }
}

fn words(p: &[u16]) -> Vec<(u32, u16)> {
    p.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, 0x3FD4), (0x2008, 0x3FFF)]).collect()
}

fn base(ch: &Chip) -> (CircuitBuilder<'_>, NetId) {
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let vdd = b.net("VDD");
    b.add(Part::Supply { name: "V1".into(), net: vdd, volts: 5.0, ohms: 0.2, ramp: None });
    b.pic_power(vdd, 0.003, 1.0e6);
    (b, vdd)
}

fn r(name: &str, a: NetId, b: NetId, ohms: f64) -> Part {
    Part::Resistor { name: name.into(), a, b, ohms, tol: 0.0 }
}

fn vsrc(name: &str, net: NetId, volts: f64) -> Part {
    Part::Supply { name: name.into(), net, volts, ohms: 0.5, ramp: None }
}

fn cap(name: &str, a: NetId, farads: f64) -> Part {
    Part::Capacitor { name: name.into(), a, b: GND, farads, esr: 0.0 }
}

/// Un programa que muestrea canales seguidos (a 4 MHz, ADCS = Fosc/8): por muestra, escribe ADCON0 (canal, ADON), espera `wait` vueltas de 3 µs (con `toggle` conmuta RD0 en cada
/// una), da GO, espera el fin y guarda ADRESH en 0x20 + i.
struct Prog {
    w: Vec<u16>,
    samples: usize,
}

impl Prog {
    /// `ansel`: máscara de canales analógicos; `adcon1`: VCFG; `toggle`: RD0 es salida.
    fn new(ansel: u8, adcon1: u8, toggle: bool) -> Prog {
        let mut w = vec![0x1683, 0x1703, 0x3000 | u16::from(ansel), 0x0088, 0x1303, 0x3000 | u16::from(adcon1), 0x009F];
        if toggle {
            w.push(0x0188); // CLRF TRISD
        }
        w.push(0x1283);
        Prog { w, samples: 0 }
    }

    fn sample(mut self, ch: u16, wait: u16, toggle: bool) -> Prog {
        self.w.extend([0x3000 | (0x41 | ch << 2), 0x009F]);
        if wait > 0 {
            self.w.extend([0x3000 | wait, 0x00B0]);
            let l = self.w.len() as u16;
            if toggle {
                self.w.push(0x0988); // COMF PORTD,F
            }
            self.w.extend([0x0BB0, 0x2800 | l]);
        }
        self.w.push(0x149F); // GO
        let l = self.w.len() as u16;
        self.w.extend([0x189F, 0x2800 | l, 0x081E, 0x00A0 | self.samples as u16]);
        self.samples += 1;
        self
    }

    fn done(mut self) -> Vec<u16> {
        let l = self.w.len() as u16;
        self.w.push(0x2800 | l);
        self.w
    }
}

fn run(mut c: CircuitSim, ms: u64) -> (CircuitSim, Vec<u8>) {
    c.run_until(ms * MS);
    let v = (0..8).map(|i| c.sys.bus.peek(0x20 + i)).collect();
    (c, v)
}

/// Un canal con una fuente de `volts` detrás de `ohms` (y `farads` de condensador externo, si hay).
fn channel(b: &mut CircuitBuilder<'_>, pin: &str, volts: f64, ohms: f64, farads: f64) -> NetId {
    let (src, an) = (b.net(&format!("SRC_{pin}")), b.net(&format!("{pin}_NET")));
    b.add(vsrc(&format!("V_{pin}"), src, volts)).add(r(&format!("R_{pin}"), src, an, ohms));
    if farads > 0.0 {
        b.add(cap(&format!("C_{pin}"), an, farads));
    }
    b.pic_pin(pin, an).unwrap();
    an
}

fn acq_flag(c: &CircuitSim) -> bool {
    c.diagnostics.iter().any(|d| d.kind == DiagKind::AdcValidity && d.component.contains("acq"))
}

#[test]
fn a_high_impedance_sensor_reads_wrong_with_a_short_acquisition_and_the_network_says_so() {
    let ch = chip();
    let read = |ohms: f64, wait: u16| {
        let (mut b, _) = base(&ch);
        channel(&mut b, "RA0", 4.0, ohms, 0.0);
        b.program(words(&Prog::new(0x01, 0, false).sample(0, wait, false).done()));
        run(b.build().unwrap(), 6)
    };
    let (c, v) = read(1_000.0, 2);
    assert!((200..=208).contains(&v[0]), "{}", v[0]);
    assert!(!acq_flag(&c), "{:?}", c.diagnostics);
    let (c, v) = read(1_000_000.0, 1);
    assert!(v[0] < 150, "{}", v[0]);
    assert!(acq_flag(&c), "adquisición insuficiente con 1 MΩ: {:?}", c.diagnostics);
    let (c, v) = read(1_000_000.0, 250);
    assert!((200..=208).contains(&v[0]), "{}", v[0]);
    assert!(!acq_flag(&c), "{:?}", c.diagnostics);
}

#[test]
fn alternating_a_0_v_and_a_5_v_channel_leaves_the_previous_charge_in_the_next_reading() {
    let ch = chip();
    let read = |first: u16| {
        let (mut b, _) = base(&ch);
        channel(&mut b, "RA0", 0.0, 470_000.0, 0.0);
        channel(&mut b, "RA1", 5.0, 470_000.0, 0.0);
        // canal 1 con una adquisición larga y después el canal `first` (largo) y otra vez el 1 con poca espera
        b.program(words(&Prog::new(0x03, 0, false).sample(1, 250, false).sample(first, 250, false).sample(1, 1, false).done()));
        run(b.build().unwrap(), 6).1
    };
    let after_zero = read(0);
    let after_five = read(1);
    assert!(after_five[2] >= 250, "tras un canal a 5 V el siguiente a 5 V sale entero: {after_five:?}");
    // CHOLD (10 pF) llega a 0 V y al conectarse a un pin cargado a 5 V (50 pF) lo baja 0,8 V, que una fuente de 470 kΩ tarda en devolver
    assert!(after_zero[2] < 240 && after_zero[2] > 150, "tras un canal a 0 V la lectura con poca espera queda baja por la carga residual: {after_zero:?}");
    assert!(after_zero[0] >= 250 && after_zero[1] < 5, "con espera larga cada canal lee lo suyo: {after_zero:?}");
}

#[test]
fn an_external_capacitor_shares_its_charge_and_recovers_through_the_source_impedance() {
    let ch = chip();
    // sin condensador, 100 kΩ y poca espera: lee bajo; con 100 nF la fuente ya cargó el condensador y la lectura es buena
    let read = |farads: f64| {
        let (mut b, _) = base(&ch);
        channel(&mut b, "RA0", 3.0, 100_000.0, farads);
        // el condensador ya estaba cargado a la tensión de la fuente cuando el chip arrancó (con 100 kΩ tardaría 10 ms en cargarse)
        b.precharge("C_RA0", 3.0);
        b.program(words(&Prog::new(0x01, 0, false).sample(0, 1, false).done()));
        run(b.build().unwrap(), 6).1[0]
    };
    let bare = read(0.0);
    let with_cap = read(100e-9);
    assert!(bare < 140, "{bare}");
    assert!((148..=158).contains(&with_cap), "3 V sobre 5 V a 8 bits son 153: {with_cap}");
    // el intercambio de carga: con 100 pF y 1 MΩ el condensador cede carga a CHOLD (10 pF) y baja unos 0,2 V, y se recupera con τ = R·C (≈ 160 µs)
    let (mut b, _) = base(&ch);
    channel(&mut b, "RA0", 3.0, 1_000_000.0, 100e-12);
    channel(&mut b, "RA1", 0.0, 1_000.0, 0.0);
    // 750 µs en el canal de 0 V (CHOLD a 0 V, mientras el RC de RA0 se carga) y después el canal de 3 V con poca espera
    b.program(words(&Prog::new(0x03, 0, false).sample(1, 250, false).sample(0, 1, false).done()));
    let mut c = b.build().unwrap();
    let mut min = f64::MAX;
    let mut before = 0.0;
    while c.sys.cpu.time.ps() < 6 * MS {
        c.step();
        let v = c.net_volts("RA0_NET").unwrap();
        let t = c.sys.cpu.time.ps();
        if t > 700 * US && t < 770 * US {
            before = v;
        }
        if t > 775 * US {
            min = min.min(v);
        }
    }
    let final_v = c.net_volts("RA0_NET").unwrap();
    assert!(before > 2.9, "antes de conectar CHOLD, el condensador está cargado por la fuente: {before}");
    assert!(final_v > 2.97, "se recupera: {final_v}");
    assert!(min < before - 0.1 && min > 2.0, "al conectar CHOLD el condensador externo cede carga: mínimo {min} desde {before}");
}

#[test]
fn a_disconnected_sensor_reads_what_the_previous_channel_left_in_the_sampling_capacitor() {
    let ch = chip();
    let read = |previous: u16| {
        let (mut b, _) = base(&ch);
        channel(&mut b, "RA1", 5.0, 10_000.0, 0.0);
        channel(&mut b, "RA2", 0.0, 10_000.0, 0.0);
        // RA0: pin al aire, sin nada conectado
        let open = b.net("OPEN");
        b.pic_pin("RA0", open).unwrap();
        b.program(words(&Prog::new(0x07, 0, false).sample(previous, 40, false).sample(0, 20, false).done()));
        run(b.build().unwrap(), 6).1
    };
    let after_five = read(1);
    let after_zero = read(2);
    assert!(after_five[0] >= 250 && after_zero[0] < 5);
    // CHOLD (10 pF) comparte su carga con la capacidad del pin (50 pF) y la fuga de 100 MΩ: 5 V · 10/60 ≈ 0,83 V → ≈ 42
    assert!((35..=50).contains(&after_five[1]), "{after_five:?}");
    assert!(after_zero[1] < 10, "{after_zero:?}");
}

#[test]
fn a_floating_external_reference_makes_the_conversion_invalid_and_is_reported() {
    let ch = chip();
    let build = |connect: bool| {
        let (mut b, _) = base(&ch);
        channel(&mut b, "RA0", 1.5, 1_000.0, 0.0);
        let refp = if connect {
            let n = b.net("VREFP");
            b.add(vsrc("VREF", n, 3.0));
            n
        } else {
            b.net("VREFP")
        };
        b.pic_pin("RA3", refp).unwrap();
        // ADCON1 = 0x10: VCFG0 = 1 (VREF+ en RA3)
        b.program(words(&Prog::new(0x09, 0x10, false).sample(0, 4, false).done()));
        run(b.build().unwrap(), 6)
    };
    let (ok, v) = build(true);
    assert!((125..=131).contains(&v[0]), "1,5 V contra una referencia de 3 V: {}", v[0]);
    assert!(!ok.diagnostics.iter().any(|d| d.kind == DiagKind::AdcValidity), "{:?}", ok.diagnostics);
    let (bad, _) = build(false);
    let d = bad.diagnostics.iter().find(|d| d.kind == DiagKind::AdcValidity && d.component.contains("ref")).unwrap_or_else(|| panic!("{:?}", bad.diagnostics));
    assert!(d.cause.contains("validez"), "{}", d.cause);
}

#[test]
fn a_nearby_toggling_pin_disturbs_a_high_impedance_input_through_its_coupling_capacitance() {
    let ch = chip();
    let readings = |coupling: f64| {
        let (mut b, _) = base(&ch);
        let an = channel(&mut b, "RA0", 2.0, 100_000.0, 0.0);
        let agg = b.net("AGG");
        b.pic_pin("RD0", agg).unwrap();
        b.add(r("R_AGG", agg, GND, 100_000.0));
        if coupling > 0.0 {
            b.add(Part::Capacitor { name: "C_COUPLE".into(), a: agg, b: an, farads: coupling, esr: 0.0 });
        }
        let mut p = Prog::new(0x01, 0, true).sample(0, 30, true);
        for k in 1..=6 {
            p = p.sample(0, k, true);
        }
        b.program(words(&p.done()));
        run(b.build().unwrap(), 8).1
    };
    let quiet = readings(0.0);
    let noisy = readings(20e-12);
    let spread = |v: &[u8]| v[1..7].iter().max().unwrap() - v[1..7].iter().min().unwrap();
    assert!(spread(&quiet) <= 3, "sin acoplamiento las seis lecturas coinciden: {quiet:?}");
    assert!(spread(&noisy) >= 6, "con 20 pF de acoplamiento la lectura depende de la fase del pin vecino: {noisy:?}");
}

#[test]
fn a_ripple_on_vdd_moves_a_ratiometric_reading_but_not_one_taken_against_an_external_reference() {
    let ch = chip();
    let read = |external: bool| {
        let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
        let vdd = b.net("VDD");
        // VDD cae de 5,0 V a 4,4 V entre los 100 y los 400 µs
        b.add(Part::Supply {
            name: "V1".into(),
            net: vdd,
            volts: 5.0,
            ohms: 0.2,
            ramp: Some(vec![(SimTime::ZERO, 5.0), (SimTime::ZERO.plus_ps(100 * US), 5.0), (SimTime::ZERO.plus_ps(400 * US), 4.4), (SimTime::ZERO.plus_ps(10 * MS), 4.4)]),
        });
        b.pic_power(vdd, 0.003, 1.0e6);
        channel(&mut b, "RA0", 2.5, 1_000.0, 0.0);
        let mut adcon1 = 0;
        let mut ansel = 0x01;
        if external {
            let n = b.net("VREFP");
            b.add(vsrc("VREF", n, 5.0));
            b.pic_pin("RA3", n).unwrap();
            adcon1 = 0x10;
            ansel = 0x09;
        }
        // una lectura al principio (VDD = 5 V) y otra tras unos 500 µs (VDD = 4,4 V)
        b.program(words(&Prog::new(ansel, adcon1, false).sample(0, 2, false).sample(0, 150, false).done()));
        run(b.build().unwrap(), 6).1
    };
    let ratio = read(false);
    let fixed = read(true);
    assert!((125..=131).contains(&ratio[0]) && ratio[1] >= 142, "ratiométrico: 2,5 V sobre VDD sube al caer VDD: {ratio:?}");
    assert!((125..=131).contains(&fixed[0]) && (125..=131).contains(&fixed[1]), "con VREF+ fija no cambia: {fixed:?}");
}

/// Una lectura de 2,5 V con VDD de referencia: `ramp` es (µs, V) de VDD.
fn ratio_reading(ch: &Chip, ramp: Vec<(u64, f64)>) -> (u8, Option<SimTime>) {
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let vdd = b.net("VDD");
    b.add(Part::Supply { name: "V1".into(), net: vdd, volts: 5.0, ohms: 0.2, ramp: Some(ramp.into_iter().map(|(us, v)| (SimTime::ZERO.plus_ps(us * US), v)).collect()) });
    b.pic_power(vdd, 0.003, 1.0e6);
    channel(&mut b, "RA0", 2.5, 1_000.0, 0.0);
    b.program(words(&Prog::new(0x01, 0, false).sample(0, 20, false).done()));
    let mut c = b.build().unwrap();
    let mut go_at = None;
    while c.sys.cpu.time.ps() < 2 * MS {
        c.step();
        if go_at.is_none() && c.sys.bus.peek(0x1F) & 2 != 0 {
            go_at = Some(c.sys.cpu.time);
        }
    }
    (c.sys.bus.peek(0x20), go_at)
}

#[test]
fn a_vdd_ripple_during_the_conversion_is_weighed_by_when_each_bit_is_decided() {
    let ch = chip();
    let (at_5v, go) = ratio_reading(&ch, vec![(0, 5.0)]);
    let (at_4v4, _) = ratio_reading(&ch, vec![(0, 4.4)]);
    assert!(at_4v4 > at_5v + 10, "{at_5v} y {at_4v4}");
    // VDD baja de 5 V a 4,4 V durante los ~25 µs de la conversión (que empieza en el GO de la primera pasada)
    let go = go.expect("GO").ps() / US;
    let (during, _) = ratio_reading(&ch, vec![(0, 5.0), (go - 1, 5.0), (go + 29, 4.4)]);
    // los bits altos se deciden pronto, con la referencia casi intacta: la lectura queda cerca de la de 5 V, no de la de 4,4 V
    assert!(during >= at_5v && during < at_5v + (at_4v4 - at_5v) / 2, "5 V: {at_5v}, 4,4 V: {at_4v4}, durante la conversión: {during}");
}

fn words_ec(p: &[u16]) -> Vec<(u32, u16)> {
    p.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, 0x3CD3), (0x2008, 0x3FFF)]).collect()
}

fn base_at(ch: &Chip, vdd_volts: f64) -> CircuitBuilder<'_> {
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let vdd = b.net("VDD");
    b.add(Part::Supply { name: "V1".into(), net: vdd, volts: vdd_volts, ohms: 0.2, ramp: None });
    b.pic_power(vdd, 0.003, 1.0e6);
    b
}

#[test]
fn the_sampling_capacitor_is_connected_from_the_write_not_from_the_next_cycle() {
    // a 4 MHz el ciclo dura 1 µs y la escritura de ADCON0 cae a ¾ de él: en los 250 ns que quedan CHOLD se carga por RIC + RSS (RSS crece al bajar VDD) desde un pin que un
    // condensador externo grande sujeta a la tensión de la fuente
    let ch = chip();
    let sw = pyxpic_sim::adc::SamplingSwitch::from_spec(&ch.el).unwrap();
    let after_first_cycle = |vdd: f64| {
        let mut b = base_at(&ch, vdd);
        channel(&mut b, "RA0", vdd, 100.0, 10e-6);
        b.precharge("C_RA0", vdd);
        b.program(words_ec(&Prog::new(0x01, 0, false).sample(0, 0, false).done()));
        let mut c = b.build().unwrap();
        c.sys.set_clock_hz(4_000_000);
        while c.sys.analog.adc_sampling.is_none() && c.sys.cpu.time.ps() < 5 * MS {
            c.step();
        }
        assert!(c.sys.analog.adc_sampling.is_some(), "el ADC conectó el canal");
        c.sys.analog.v_hold
    };
    for vdd in [5.0, 3.0] {
        let got = after_first_cycle(vdd);
        let tau = sw.ohms(vdd) * sw.chold_f();
        let (lo, hi) = (vdd * (1.0 - (-240e-9 / tau).exp()), vdd * (1.0 - (-260e-9 / tau).exp()));
        assert!(got > lo * 0.97 && got < hi * 1.03, "a {vdd} V: CHOLD {got} V, esperado entre {lo} y {hi} (τ = {:.0} ns)", tau * 1e9);
    }
    // con más resistencia en el interruptor (VDD menor) CHOLD llega menos lejos en el mismo tiempo, en proporción a VDD
    assert!(after_first_cycle(5.0) / 5.0 > after_first_cycle(3.0) / 3.0 * 1.05);
}

#[test]
fn the_acquisition_warning_flips_at_half_an_lsb_of_difference_between_the_hold_capacitor_and_the_source() {
    let ch = chip();
    let lsb = 5.0 / 1024.0;
    let run_with = |k: f64| {
        let mut b = base_at(&ch, 5.0);
        // la fuente da 2,5 V y el condensador externo (10 µF, que su fuente de 100 kΩ apenas mueve en un milisegundo) quedó `k` LSb por encima
        channel(&mut b, "RA0", 2.5, 100_000.0, 10e-6);
        b.pin_leak("RA0", 0.0).unwrap();
        b.precharge("C_RA0", 2.5 + k * lsb);
        b.program(words(&Prog::new(0x01, 0, false).sample(0, 60, false).done()));
        run(b.build().unwrap(), 3).0
    };
    assert!(!acq_flag(&run_with(0.0)));
    assert!(!acq_flag(&run_with(0.49)), "0,49 LSb está dentro");
    assert!(acq_flag(&run_with(0.51)), "0,51 LSb está fuera");
    assert!(acq_flag(&run_with(-0.51)), "y por debajo igual");
    assert!(!acq_flag(&run_with(-0.49)));
}

/// Una conversión de 1,25 V contra VREF+ externa que parte de 5 V y baja a 2,5 V en `step_us` (µs absolutos, 50 ns de bajada); `None` = no baja. Devuelve ADRESH y la hora de GO (µs).
fn ext_ref_reading(ch: &Chip, step_us: Option<f64>) -> (u8, f64) {
    let mut b = base_at(ch, 5.0);
    channel(&mut b, "RA0", 1.25, 1_000.0, 0.0);
    let n = b.net("VREFP");
    let ramp = match step_us {
        None => None,
        Some(t) => {
            let at = |us: f64| SimTime::ZERO.plus_ps((us * US as f64) as u64);
            Some(vec![(SimTime::ZERO, 5.0), (at(t), 5.0), (at(t + 0.05), 2.5), (at(10_000.0), 2.5)])
        }
    };
    b.add(Part::Supply { name: "VREF".into(), net: n, volts: 5.0, ohms: 0.5, ramp });
    b.pic_pin("RA3", n).unwrap();
    b.program(words_ec(&Prog::new(0x09, 0x10, false).sample(0, 30, false).done()));
    let mut c = b.build().unwrap();
    c.sys.set_clock_hz(4_000_000);
    let mut go = None;
    while c.sys.cpu.time.ps() < 2 * MS {
        c.step();
        if go.is_none() && c.sys.bus.peek(0x1F) & 2 != 0 {
            go = Some(c.sys.cpu.time.ps() as f64 / US as f64);
        }
    }
    (c.sys.bus.peek(0x20), go.expect("GO"))
}

#[test]
fn a_change_of_the_external_reference_weighs_by_the_bit_being_decided_when_it_happens() {
    let ch = chip();
    let (steady, go) = ext_ref_reading(&ch, None);
    assert!((63..=65).contains(&steady), "1,25 V sobre 5 V: {steady}");
    // antes de GO la referencia ya vale 2,5 V durante toda la conversión
    let (early, _) = ext_ref_reading(&ch, Some(go - 3.0));
    assert!((126..=130).contains(&early), "{early}");
    // a mitad de la conversión (TAD = 2 µs) solo los bits bajos ven la referencia nueva: el bit más significativo manda
    let (mid, _) = ext_ref_reading(&ch, Some(go + 10.0));
    assert!((62..=70).contains(&mid), "{mid}");
    let (late, _) = ext_ref_reading(&ch, Some(go + 19.0));
    assert!((62..=66).contains(&late), "{late}");
    let (first_bits, _) = ext_ref_reading(&ch, Some(go + 3.0));
    assert!((69..=85).contains(&first_bits) && first_bits > mid + 3, "tras el primer bit: {first_bits} (a mitad {mid}, antes {early})");
}

#[test]
fn the_input_leakage_current_shifts_a_reading_through_a_high_impedance_source_with_its_sign() {
    let ch = chip();
    let max_a = ch.el.param("adc.ileak_na").and_then(|p| p.max).unwrap() * 1e-9;
    let read = |leak: f64| {
        let mut b = base_at(&ch, 5.0);
        channel(&mut b, "RA0", 2.5, 100_000.0, 0.0);
        b.pin_leak("RA0", leak).unwrap();
        b.program(words(&Prog::new(0x01, 0, false).sample(0, 100, false).done()));
        run(b.build().unwrap(), 3).1[0]
    };
    let (none, out, into) = (read(0.0), read(max_a), read(-max_a));
    // ±500 nA sobre 100 kΩ son ±50 mV = ±2,5 códigos de 8 bits
    assert!((126..=129).contains(&none), "{none}");
    assert!(out + 2 <= none && out + 3 >= none - 1, "hacia masa baja la lectura: {out} contra {none}");
    assert!(into >= none + 2 && into <= none + 4, "hacia el pin la sube: {into} contra {none}");
}

#[test]
fn go_ends_the_connection_of_the_hold_capacitor_at_the_instruction_that_sets_it() {
    // a 20 MHz hay 200 ns entre la escritura que enciende el ADC y la que pone GO: lo que CHOLD tiene en ese momento (1 − e^(−200 ns/τ) de VDD) es lo que se convierte; si la
    // red siguiera cargándolo 50 ns más (hasta el final del ciclo de GO) saldrían unos 10 códigos de más
    let ch = chip();
    let sw = pyxpic_sim::adc::SamplingSwitch::from_spec(&ch.el).unwrap();
    let mut b = base_at(&ch, 5.0);
    channel(&mut b, "RA1", 5.0, 100.0, 10e-6);
    b.precharge("C_RA1", 5.0);
    b.program(words_ec(&Prog::new(0x02, 0, false).sample(1, 0, false).done()));
    let mut c = b.build().unwrap();
    c.sys.set_clock_hz(20_000_000);
    c.run_until(3 * MS);
    let tau = sw.ohms(5.0) * sw.chold_f();
    let want = 256.0 * (1.0 - (-200e-9 / tau).exp());
    let got = f64::from(c.sys.bus.peek(0x20));
    assert!((got - want).abs() <= 3.0, "ADRESH {got}, esperado {want:.1} (τ = {:.0} ns)", tau * 1e9);
}

#[test]
fn a_channel_outside_the_circuit_keeps_its_residual_charge_between_conversions() {
    // RA0 está en la red (el ADC es de red), pero RA1 y RA2 solo existen como fuentes equivalentes: el condensador sigue siendo uno solo y arrastra su carga de un canal al otro
    let ch = chip();
    let mut b = base_at(&ch, 5.0);
    channel(&mut b, "RA0", 0.0, 1_000.0, 0.0);
    b.program(words(&Prog::new(0x07, 0, false).sample(1, 250, false).sample(2, 1, false).done()));
    let mut c = b.build().unwrap();
    c.sys.analog.set_input(1, 5.0, 100_000.0);
    c.sys.analog.set_input(2, 0.0, 100_000.0);
    let (_, v) = run(c, 6);
    assert!(v[0] >= 250, "{v:?}");
    assert!((1..=20).contains(&v[1]), "tras unos 5 µs a 0 V por 100 kΩ (τ ≈ 1,1 µs) queda aún carga del canal anterior: {v:?}");
}
