//! M3p: el consumo del chip sale de las curvas del fabricante (IDD según el origen y la frecuencia del reloj, IPD en SLEEP, módulos activos), con su fiabilidad, y la red lo
//! traduce en caída de VDD, brown-out y alimentación parásita. Las corrientes de los pines no están aquí: las pone la red.
use std::path::PathBuf;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_sim::circuit::{CircuitBuilder, CircuitSim, Confidence, DiagKind, NetId, Part};
use pyxpic_sim::consumption::Case;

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

/// CONFIG1: `fosc` en los tres bits bajos, WDT según `wdt`, BOREN según `boren` (bits 9:8); BOR4V = 1 (4,0 V).
fn words(p: &[u16], fosc: u16, wdt: bool, boren: u16) -> Vec<(u32, u16)> {
    let c1 = 0x3C00 | (boren << 8) | 0xC0 | 0x10 | (u16::from(wdt) << 3) | fosc;
    p.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, c1), (0x2008, 0x3FFF)]).collect()
}

const IDLE: [u16; 1] = [0x2800];
const SLEEP: [u16; 2] = [0x0063, 0x2800];
/// CM1CON0 y CM2CON0 con ON = 1 y después SLEEP.
const SLEEP_COMP: [u16; 8] = [0x1283, 0x1703, 0x3080, 0x0087, 0x0088, 0x0063, 0x2800, 0x2800];
/// Comparadores, CVREF (alto), ADC y el oscilador de T1 encendidos y después un bucle.
const MANY: [u16; 17] = [0x1283, 0x1703, 0x3080, 0x0087, 0x0088, 0x1303, 0x1683, 0x3080, 0x0097, 0x1283, 0x3001, 0x009F, 0x3008, 0x0090, 0x2800, 0x2800, 0x2800];

fn supply(b: &mut CircuitBuilder<'_>, vdd: NetId, volts: f64, ohms: f64) {
    b.add(Part::Supply { name: "V1".into(), net: vdd, volts, ohms, ramp: None });
}

/// Un chip con consumo del fabricante, EC a `hz`.
fn ec(ch: &Chip, hz: u64, ohms: f64, volts: f64, case: Case, program: &[u16], wdt: bool, boren: u16) -> CircuitSim {
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let vdd = b.net("VDD");
    supply(&mut b, vdd, volts, ohms);
    b.pic_power_datasheet(vdd, 1.0e6, case).program(words(program, 3, wdt, boren));
    let mut c = b.build().unwrap();
    c.sys.set_clock_hz(hz);
    c
}

fn amps(c: &mut CircuitSim) -> (f64, Confidence) {
    c.chip_current().expect("el consumo sale del modelo")
}

fn near(got: f64, want: f64, tol: f64, what: &str) {
    assert!((got - want).abs() <= want.abs() * tol, "{what}: {got:e} contra {want:e}");
}

#[test]
fn the_current_follows_the_manufacturers_curve_with_the_clock_frequency() {
    let ch = chip();
    // EC, típico, 5 V: donde la tabla (D013, D014) da el punto manda la tabla y es documentado (1 MHz 0,47 mA, 4 MHz 0,85 mA); el resto sale de la Figura 18-1 (2 MHz 0,47 mA,
    // 10 MHz 1,73, 16 MHz 2,61, 20 MHz 3,10) y es una estimación
    for (hz, ma, conf) in [
        (1_000_000, 0.47, Confidence::Documented),
        (2_000_000, 0.47, Confidence::Estimated),
        (4_000_000, 0.85, Confidence::Documented),
        (10_000_000, 1.73, Confidence::Estimated),
        (16_000_000, 2.61, Confidence::Estimated),
        (20_000_000, 3.10, Confidence::Estimated),
    ] {
        let mut c = ec(&ch, hz, 0.2, 5.0, Case::Typical, &IDLE, false, 0);
        c.run_until(300 * US);
        let (a, got) = amps(&mut c);
        near(a, ma * 1e-3, 0.02, &format!("{} MHz", hz / 1_000_000));
        assert_eq!(got, conf, "{hz} Hz");
    }
    // el máximo: 1 MHz 0,69 mA (D013) y 20 MHz 4,65 mA (Figura 18-2)
    for (hz, ma) in [(1_000_000, 0.69), (20_000_000, 4.65)] {
        let mut c = ec(&ch, hz, 0.2, 5.0, Case::Maximum, &IDLE, false, 0);
        c.run_until(300 * US);
        near(amps(&mut c).0, ma * 1e-3, 0.02, &format!("máximo a {hz} Hz"));
        if hz == 20_000_000 {
            assert!(c.diagnostics.iter().any(|d| d.kind == DiagKind::EstimatedConsumption), "{:?}", c.diagnostics);
        }
    }
}

#[test]
fn the_table_wins_over_the_graph_where_they_disagree_and_the_graph_fills_the_gaps() {
    let ch = chip();
    // EC a 1 MHz y 5 V: la tabla dice 0,47 mA (típico) y 0,69 mA (máximo), la gráfica 0,27 y 0,42: el simulador usa la tabla
    let at = |hz: u64, volts: f64, case: Case| {
        let mut c = ec(&ch, hz, 0.01, volts, case, &IDLE, false, 0);
        c.run_until(300 * US);
        amps(&mut c)
    };
    near(at(1_000_000, 5.0, Case::Typical).0, 0.47e-3, 0.02, "tabla típica");
    near(at(1_000_000, 5.0, Case::Maximum).0, 0.69e-3, 0.02, "tabla máxima");
    // a 3 V la tabla D013 da 0,28 mA a 1 MHz y a 2 V 0,17 mA
    near(at(1_000_000, 3.0, Case::Typical).0, 0.28e-3, 0.02, "tabla 3 V");
    near(at(1_000_000, 2.0, Case::Typical).0, 0.17e-3, 0.03, "tabla 2 V");
    // a 4 V no hay tabla: manda la gráfica (0,22 mA) y se dice
    let (a4, c4) = at(1_000_000, 4.0, Case::Typical);
    near(a4, 0.22e-3, 0.03, "gráfica 4 V");
    assert_eq!(c4, Confidence::Estimated);
    // entre 1 y 4 MHz a 5 V la recta une el punto de tabla con el de la gráfica de 2 MHz y éste con la tabla de 4 MHz: a 3 MHz (0,47 + 0,85)/2 = 0,66 mA, estimado
    let (a3, c3) = at(3_000_000, 5.0, Case::Typical);
    near(a3, 0.66e-3, 0.02, "3 MHz");
    assert_eq!(c3, Confidence::Estimated);
    // justo por encima de 3 V (tabla) y por debajo de 4 V (gráfica) el peso es casi todo de la tabla: sigue siendo documentado
    let (a3v, c3v) = at(1_000_000, 3.0005, Case::Typical);
    near(a3v, 0.28e-3, 0.02, "3,0005 V");
    assert_eq!(c3v, Confidence::Documented);
    // IDD típico a otra temperatura: el datasheet no da la dependencia; se mantiene el valor y se estima
    let mut hot = ec(&ch, 4_000_000, 0.01, 5.0, Case::Typical, &IDLE, false, 0);
    hot.sys.analog.temp_c = 85.0;
    hot.run_until(300 * US);
    let (ah, ch_) = amps(&mut hot);
    near(ah, 0.85e-3, 0.02, "4 MHz a 85 °C");
    assert_eq!(ch_, Confidence::Estimated);
    // la curva sigue siendo continua y no decrece al pasar de la tabla a la gráfica
    let mut prev = 0.0;
    for mhz in 1..=20u64 {
        let a = at(mhz * 1_000_000, 5.0, Case::Typical).0;
        assert!(a >= prev - 1e-9, "{mhz} MHz: {a:e} tras {prev:e}");
        prev = a;
    }
}

#[test]
fn the_vdd_dependence_of_the_current_comes_from_the_curves_at_each_voltage() {
    let ch = chip();
    // 4 MHz EC típico: 2 V 0,28 mA, 3 V 0,48, 4 V 0,68, 5 V 0,85, 5,5 V 0,97
    for (v, ma) in [(2.5, 0.38), (3.0, 0.48), (4.0, 0.68), (5.0, 0.85), (5.5, 0.97)] {
        let mut c = ec(&ch, 4_000_000, 0.01, v, Case::Typical, &IDLE, false, 0);
        c.run_until(300 * US);
        near(amps(&mut c).0, ma * 1e-3, 0.04, &format!("{v} V"));
    }
}

#[test]
fn the_oscillator_origin_selects_the_curve_and_a_table_value_is_documented() {
    let ch = chip();
    // XT a 4 MHz y 5 V: tabla D012, 0,9 mA típico, documentada
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let vdd = b.net("VDD");
    supply(&mut b, vdd, 5.0, 0.1);
    b.pic_power_datasheet(vdd, 1.0e6, Case::Typical).program(words(&IDLE, 1, false, 0));
    let mut c = b.build().unwrap();
    c.sys.set_clock_hz(4_000_000);
    c.run_until(300 * US);
    assert_eq!(c.sys.clock_origin(), Some("XT"));
    let (a, conf) = amps(&mut c);
    near(a, 0.9e-3, 0.02, "XT 4 MHz");
    assert_eq!(conf, Confidence::Documented);
    // HS a 20 MHz y 5 V: D019, 4,0 mA; el mismo reloj en modo EC da 3,1 mA (otra curva)
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let vdd = b.net("VDD");
    supply(&mut b, vdd, 5.0, 0.1);
    b.pic_power_datasheet(vdd, 1.0e6, Case::Typical).program(words(&IDLE, 2, false, 0));
    let mut c = b.build().unwrap();
    c.sys.set_clock_hz(20_000_000);
    c.run_until(300 * US);
    near(amps(&mut c).0, 3.98e-3, 0.03, "HS 20 MHz");
}

#[test]
fn the_internal_oscillator_uses_its_own_curve_at_the_frequency_osccon_selects() {
    let ch = chip();
    // INTOSCIO (4): IRCF por omisión = 4 MHz (D016: 1,13 mA a 5 V); con OSCCON = 0x70 son 8 MHz (D017: 1,86 mA)
    let run = |prog: &[u16]| {
        let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
        let vdd = b.net("VDD");
        supply(&mut b, vdd, 5.0, 0.1);
        b.pic_power_datasheet(vdd, 1.0e6, Case::Typical).program(words(prog, 4, false, 0));
        let mut c = b.build().unwrap();
        c.run_until(400 * US);
        assert_eq!(c.sys.clock_origin(), Some("HFINTOSC"));
        amps(&mut c).0
    };
    near(run(&IDLE), 1.13e-3, 0.03, "4 MHz");
    near(run(&[0x1683, 0x3070, 0x008F, 0x2803]), 1.86e-3, 0.03, "8 MHz");
}

#[test]
fn sleep_drops_the_current_to_the_power_down_base_and_adds_the_active_modules() {
    let ch = chip();
    let mut run = ec(&ch, 4_000_000, 0.2, 5.0, Case::Typical, &SLEEP, false, 0);
    run.run_until(100 * US);
    assert!(run.sys.cpu.halted, "duerme");
    let (a, conf) = amps(&mut run);
    // D020 típico a 5 V: 0,35 µA (con el WDT y el BOR apagados), documentado
    near(a, 0.35e-6, 0.03, "IPD base");
    assert_eq!(conf, Confidence::Documented);
    // con los dos comparadores encendidos se suman 120 µA (D023)
    let mut comp = ec(&ch, 4_000_000, 0.2, 5.0, Case::Typical, &SLEEP_COMP, false, 0);
    comp.run_until(200 * US);
    assert!(comp.sys.cpu.halted);
    near(amps(&mut comp).0, 120.35e-6, 0.03, "IPD con comparadores");
}

#[test]
fn enabling_the_watchdog_adds_its_current_while_asleep() {
    let ch = chip();
    let mut off = ec(&ch, 4_000_000, 0.2, 5.0, Case::Typical, &SLEEP, false, 0);
    let mut on = ec(&ch, 4_000_000, 0.2, 5.0, Case::Typical, &SLEEP, true, 0);
    off.run_until(200 * US);
    on.run_until(200 * US);
    assert!(off.sys.cpu.halted && on.sys.cpu.halted);
    let (a_off, a_on) = (amps(&mut off).0, amps(&mut on).0);
    // D021: 3,0 µA a 5 V
    near(a_on - a_off, 3.0e-6, 0.03, "WDT");
    // el máximo industrial es 7 µA
    let mut max = ec(&ch, 4_000_000, 0.2, 5.0, Case::Maximum, &SLEEP, true, 0);
    max.run_until(200 * US);
    near(amps(&mut max).0, 1.8e-6 + 7.0e-6, 0.03, "IPD máximo con WDT");
}

#[test]
fn the_brown_out_detector_adds_current_except_in_sleep_when_it_is_configured_that_way() {
    let ch = chip();
    // BOREN = 11 (siempre): 85 µA a 5 V (D022); BOREN = 10 (apagado en SLEEP): no suma al dormir
    let mut always = ec(&ch, 4_000_000, 0.2, 5.0, Case::Typical, &SLEEP, false, 3);
    let mut not_in_sleep = ec(&ch, 4_000_000, 0.2, 5.0, Case::Typical, &SLEEP, false, 2);
    always.run_until(200 * US);
    not_in_sleep.run_until(200 * US);
    near(amps(&mut always).0, 85.35e-6, 0.03, "BOR siempre");
    near(amps(&mut not_in_sleep).0, 0.35e-6, 0.03, "BOR apagado en SLEEP");
}

#[test]
fn the_power_down_current_keeps_the_typical_and_maximum_profiles_apart() {
    let ch = chip();
    let at = |t: f64, case: Case| {
        let mut c = ec(&ch, 4_000_000, 0.2, 5.0, case, &SLEEP, false, 0);
        c.sys.analog.temp_c = t;
        c.run_until(100 * US);
        let r = amps(&mut c);
        (r.0, r.1, c.diagnostics.iter().find(|d| d.kind == DiagKind::EstimatedConsumption).map(|d| d.cause.clone()))
    };
    // típico a 25 °C: dato de tabla
    let (a, conf, diag) = at(25.0, Case::Typical);
    near(a, 0.35e-6, 0.03, "25 °C típico");
    assert_eq!((conf, diag), (Confidence::Documented, None));
    // típico a otra temperatura: el datasheet no lo da. Se mantiene el de 25 °C como referencia aproximada *Unknown* (sin garantizar que sea cota) y el aviso cita el máximo, que no se confunde con el típico
    for t in [55.0, 85.0, 105.0] {
        let (a, conf, diag) = at(t, Case::Typical);
        near(a, 0.35e-6, 0.03, &format!("{t} °C típico"));
        assert_eq!(conf, Confidence::Unknown, "{t} °C");
        assert!(diag.unwrap().contains("el máximo a"), "el aviso da la cota superior");
    }
    // máximo: el de 85 °C vale de -40 a 85 °C y es documentado; de 85 a 125 °C se interpola entre los dos máximos (estimado)
    let (a, conf, _) = at(55.0, Case::Maximum);
    near(a, 1.8e-6, 0.03, "55 °C máximo");
    assert_eq!(conf, Confidence::Documented);
    near(at(85.0, Case::Maximum).0, 1.8e-6, 0.03, "85 °C máximo");
    let (a, conf, _) = at(105.0, Case::Maximum);
    near(a, 1.8e-6 * (15.0f64 / 1.8).sqrt(), 0.03, "105 °C máximo");
    assert_eq!(conf, Confidence::Estimated);
    near(at(125.0, Case::Maximum).0, 15e-6, 0.03, "125 °C máximo");
    // y los dos perfiles no se tocan en ningún punto
    for t in [25.0, 55.0, 85.0, 125.0] {
        assert!(at(t, Case::Typical).0 < at(t, Case::Maximum).0, "{t} °C");
    }
}

#[test]
fn a_supply_with_a_high_internal_resistance_drops_vdd_in_proportion_to_the_current() {
    let ch = chip();
    // 100 Ω: VDD = 5 - 100·I(VDD) con la corriente que da la curva a esa tensión
    for hz in [1_000_000, 4_000_000, 16_000_000] {
        let mut c = ec(&ch, hz, 100.0, 5.0, Case::Typical, &IDLE, false, 0);
        c.run_until(300 * US);
        let v = c.net_volts("VDD").unwrap();
        let (a, _) = amps(&mut c);
        assert!((v - (5.0 - 100.0 * a)).abs() < 0.01, "{hz} Hz: VDD {v}, corriente {a:e}");
    }
    let mut slow = ec(&ch, 1_000_000, 100.0, 5.0, Case::Typical, &IDLE, false, 0);
    let mut fast = ec(&ch, 16_000_000, 100.0, 5.0, Case::Typical, &IDLE, false, 0);
    slow.run_until(300 * US);
    fast.run_until(300 * US);
    assert!(slow.net_volts("VDD").unwrap() - fast.net_volts("VDD").unwrap() > 0.2);
}

#[test]
fn enabling_several_peripherals_raises_the_current_and_can_brown_the_chip_out() {
    let ch = chip();
    let run = |prog: &[u16]| {
        // 4 MHz EC y una fuente de 5 V con 1150 Ω, BOR a 4,0 V
        let mut c = ec(&ch, 4_000_000, 1150.0, 5.0, Case::Typical, prog, false, 3);
        c.run_until(3 * MS);
        c
    };
    let mut idle = run(&IDLE);
    let mut many = run(&MANY);
    let (a_idle, a_many) = (amps(&mut idle).0, amps(&mut many).0);
    assert!(a_many > a_idle + 100e-6, "los módulos suman: {a_idle:e} -> {a_many:e}");
    assert!(!idle.diagnostics.iter().any(|d| d.kind == DiagKind::BrownOut), "{:?}", idle.diagnostics);
    assert!(many.diagnostics.iter().any(|d| d.kind == DiagKind::BrownOut), "con los módulos la caída de {} V rebasa VBOR: {:?}", 1150.0 * a_many, many.diagnostics);
}

#[test]
fn a_pic_fed_only_through_a_pin_draws_its_real_consumption_from_the_pin() {
    let ch = chip();
    let build = |ohms: f64| {
        let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
        let (vdd, sig) = (b.net("VDD"), b.net("MOD"));
        b.add(Part::Supply { name: "MOD1".into(), net: sig, volts: 5.0, ohms, ramp: None });
        b.pic_pin("RB0", sig).unwrap();
        b.pic_power_datasheet(vdd, 1.0e6, Case::Typical).program(words(&IDLE, 3, false, 0));
        let mut c = b.build().unwrap();
        c.sys.set_clock_hz(1_000_000);
        c.run_until(4 * MS);
        c
    };
    // con 10 Ω el diodo del pin deja VDD cerca de 4,3 V y el chip corre
    let mut stiff = build(10.0);
    assert!(!stiff.sys.in_reset());
    let v_stiff = stiff.net_volts("VDD").unwrap();
    assert!((4.0..4.6).contains(&v_stiff), "{v_stiff}");
    let (a_stiff, _) = amps(&mut stiff);
    near(a_stiff, 0.30e-3, 0.10, "IDD a 1 MHz y ~4,3 V (entre la gráfica de 4 V y la tabla de 5 V)");
    assert!(stiff.diagnostics.iter().any(|d| d.kind == DiagKind::ParasiticPower));
    // con 2 kΩ la misma corriente cae 0,5 V más en la resistencia del módulo: VDD baja con el consumo real y no con un valor puesto a mano
    let mut weak = build(2_000.0);
    let v_weak = weak.net_volts("VDD").unwrap();
    let (a_weak, _) = amps(&mut weak);
    assert!(v_weak < v_stiff - 0.3 && !weak.sys.in_reset(), "{v_weak} contra {v_stiff}");
    assert!(a_weak < a_stiff, "con menos VDD la curva da menos corriente: {a_weak:e}");
}

#[test]
fn held_in_reset_the_current_is_an_estimate_and_below_the_running_one() {
    let ch = chip();
    // con el PWRT activado el chip espera 64 ms con VDD ya presente: está retenido en reset y solo consume el IPD base (suposición del simulador)
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let vdd = b.net("VDD");
    supply(&mut b, vdd, 5.0, 0.2);
    let mut w = words(&IDLE, 3, false, 0);
    w.retain(|e| e.0 != 0x2007);
    w.push((0x2007, 0x3CC3 & !0x10));
    b.pic_power_datasheet(vdd, 1.0e6, Case::Typical).program(w);
    let mut c = b.build().unwrap();
    c.run_until(2 * MS);
    assert!(c.sys.in_reset(), "el PWRT retiene el arranque");
    assert!(c.vdd_volts > 4.9);
    let (a, conf) = amps(&mut c);
    assert_eq!(conf, Confidence::Estimated);
    assert!(a < 5e-6, "en reset solo el IPD base: {a:e}");
    assert!(c.diagnostics.iter().any(|d| d.kind == DiagKind::EstimatedConsumption && d.cause.contains("en reset")), "{:?}", c.diagnostics);
}

#[test]
fn a_change_of_state_can_ramp_the_current_instead_of_stepping_it() {
    let ch = chip();
    let build = |ramp: f64| {
        let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
        let vdd = b.net("VDD");
        supply(&mut b, vdd, 5.0, 500.0);
        b.current_ramp(ramp).pic_power_datasheet(vdd, 1.0e6, Case::Typical).program(words(&IDLE, 3, false, 0));
        let mut c = b.build().unwrap();
        c.sys.set_clock_hz(4_000_000);
        c
    };
    // el primer instante de ejecución tras el reset pasa de la corriente de reset a la de ejecución: con rampa de 100 µs VDD baja despacio
    let sample = |c: &mut CircuitSim| {
        while c.sys.in_reset() {
            c.step();
        }
        let t0 = c.sys.cpu.time.ps();
        while c.sys.cpu.time.ps() < t0 + 5 * US {
            c.step();
        }
        c.net_volts("VDD").unwrap()
    };
    let (mut step, mut ramp) = (build(0.0), build(100e-6));
    let (v_step, v_ramp) = (sample(&mut step), sample(&mut ramp));
    assert!(v_ramp > v_step + 0.1, "con la rampa, a los 5 µs VDD aún no cayó: {v_ramp} contra {v_step}");
}

#[test]
fn the_low_power_and_rc_modes_use_their_documented_table_points() {
    let ch = chip();
    // (FOSC, Hz, corriente típica a 5 V, nombre): D010 LP 32 kHz 33 µA, D018 EXTRC 4 MHz 0,92 mA
    for (fosc, hz, a, name) in [(0u16, 32_000u64, 33e-6, "LP"), (7, 4_000_000, 0.92e-3, "RC")] {
        let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
        let vdd = b.net("VDD");
        supply(&mut b, vdd, 5.0, 0.01);
        b.pic_power_datasheet(vdd, 1.0e6, Case::Typical).program(words(&IDLE, fosc, false, 0));
        let mut c = b.build().unwrap();
        c.sys.set_clock_hz(hz);
        c.run_until(2 * MS);
        let (got, conf) = amps(&mut c);
        near(got, a, 0.03, name);
        assert_eq!(conf, Confidence::Documented, "{name}");
    }
}

/// CM1CON0 encendido y SLEEP (un solo comparador).
const SLEEP_ONE_COMP: [u16; 6] = [0x1283, 0x1703, 0x3080, 0x0087, 0x0063, 0x2800];
/// VRCON = 0xA0 (VREN y VRR: rango bajo) y SLEEP.
const SLEEP_CVREF_LOW: [u16; 6] = [0x1683, 0x1303, 0x30A0, 0x0097, 0x0063, 0x2800];
/// VRCON = 0x80 (VREN, rango alto) y SLEEP.
const SLEEP_CVREF_HIGH: [u16; 6] = [0x1683, 0x1303, 0x3080, 0x0097, 0x0063, 0x2800];

#[test]
fn one_comparator_counts_half_and_is_an_estimate_and_the_cvref_range_selects_its_row() {
    let ch = chip();
    let sleep = |p: &[u16]| {
        let mut c = ec(&ch, 4_000_000, 0.2, 5.0, Case::Typical, p, false, 0);
        c.run_until(200 * US);
        assert!(c.sys.cpu.halted);
        amps(&mut c)
    };
    // D023 da el consumo de los dos comparadores (120 µA a 5 V): con uno se supone la mitad y se dice
    let (one, conf) = sleep(&SLEEP_ONE_COMP);
    near(one, 60.35e-6, 0.03, "un comparador");
    assert_eq!(conf, Confidence::Estimated);
    // D024 rango alto 75 µA, D025 rango bajo 98 µA
    near(sleep(&SLEEP_CVREF_HIGH).0, 75.35e-6, 0.03, "CVREF alto");
    near(sleep(&SLEEP_CVREF_LOW).0, 98.35e-6, 0.03, "CVREF bajo");
}

#[test]
fn outside_the_curves_the_current_is_extended_and_flagged_as_an_estimate() {
    let ch = chip();
    // por encima de 20 MHz se prolonga la pendiente de la curva de 5 V (0,1225 mA/MHz): 24 MHz = 3,59 mA
    let mut hi = ec(&ch, 24_000_000, 0.05, 5.0, Case::Typical, &IDLE, false, 0);
    hi.run_until(200 * US);
    let (a, conf) = amps(&mut hi);
    near(a, 3.59e-3, 0.03, "24 MHz");
    assert_eq!(conf, Confidence::Estimated);
    // por debajo de 2 V (el datasheet no llega) baja en proporción a VDD: 1,8 V a 4 MHz son 0,28 mA · 0,9
    let mut low = ec(&ch, 4_000_000, 0.05, 1.8, Case::Typical, &IDLE, false, 0);
    low.run_until(200 * US);
    assert!(!low.sys.in_reset());
    near(amps(&mut low).0, 0.28e-3 * 0.9, 0.05, "1,8 V");
}

#[test]
fn without_a_supply_the_chip_presents_the_off_resistance_and_not_the_model_current() {
    let ch = chip();
    // 0,5 V con 1 kΩ y una resistencia de apagado de 1 kΩ: VDD = 0,25 V
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let vdd = b.net("VDD");
    supply(&mut b, vdd, 0.5, 1_000.0);
    b.pic_power_datasheet(vdd, 1_000.0, Case::Typical).program(words(&IDLE, 3, false, 0));
    let mut c = b.build().unwrap();
    c.run_until(100 * US);
    let v = c.net_volts("VDD").unwrap();
    assert!((v - 0.25).abs() < 0.02, "{v}");
}
