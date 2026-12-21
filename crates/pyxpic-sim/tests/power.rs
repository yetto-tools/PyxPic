//! El supervisor de alimentación (M3g): POR, BOR, PWRT y rampa de VDD con los datos del PIC16F887.
use pyxpic_device::ElectricalSpec;
use pyxpic_sim::power::{BorMode, PowerEvent, Ramp, SupplyConfig, SupplySpec, Supervisor};
use pyxpic_sim::{ResetKind, SimTime};
use std::path::PathBuf;

fn spec() -> SupplySpec {
    SupplySpec::from_spec(&ElectricalSpec::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887")).unwrap()).unwrap()
}
const MS: u64 = 1_000_000_000;
const US: u64 = 1_000_000;
fn cfg(bor: BorMode, bor_4v: bool, pwrt: bool) -> SupplyConfig {
    SupplyConfig { bor, bor_4v, pwrt }
}
fn ramp(p: &[(u64, f64)]) -> Ramp {
    Ramp::new(p.iter().map(|&(t, v)| (SimTime(t), v)).collect())
}

/// Avanza de `step` en `step` hasta `until` y devuelve los eventos con su hora.
fn run(s: &mut Supervisor, c: &SupplyConfig, until: u64, step: u64, asleep: impl Fn(u64) -> bool) -> Vec<(f64, PowerEvent)> {
    let mut out = Vec::new();
    let mut t = 0;
    while t <= until {
        if let Some(e) = s.evaluate(SimTime(t), c, asleep(t)) {
            out.push((t as f64 / MS as f64, e));
        }
        t += step;
    }
    out
}
fn never(_: u64) -> bool {
    false
}

#[test]
fn the_datasheet_values_are_read() {
    let s = spec();
    assert_eq!((s.vbor_4v, s.vbor_2v1, s.pwrt_s), (4.0, 2.1, 0.065));
    assert!((s.tbor_s - 100e-6).abs() < 1e-12);
    assert_eq!(s.vpor, 1.6);
}

#[test]
fn the_ramp_interpolates_and_holds_its_ends() {
    let r = ramp(&[(MS, 1.0), (3 * MS, 5.0)]);
    assert_eq!(r.at(SimTime(0)), 1.0);
    assert!((r.at(SimTime(2 * MS)) - 3.0).abs() < 1e-12);
    assert_eq!(r.at(SimTime(9 * MS)), 5.0);
}

#[test]
fn with_bor_on_the_chip_starts_when_vdd_reaches_vbor_not_before() {
    // 0 -> 5 V en 10 ms: 4,0 V a los 8 ms
    let mut s = Supervisor::new(spec(), ramp(&[(0, 0.0), (10 * MS, 5.0)]));
    let e = run(&mut s, &cfg(BorMode::On, true, false), 12 * MS, 10 * US, never);
    assert_eq!(e.len(), 1);
    assert_eq!(e[0].1, PowerEvent::Release(ResetKind::Por));
    assert!((8.0..8.02).contains(&e[0].0), "{}", e[0].0);
    assert!(!s.held());
}

#[test]
fn without_bor_the_chip_starts_at_vpor() {
    let mut s = Supervisor::new(spec(), ramp(&[(0, 0.0), (10 * MS, 5.0)]));
    let e = run(&mut s, &cfg(BorMode::Off, true, false), 12 * MS, 10 * US, never);
    assert!((3.2..3.22).contains(&e[0].0), "1,6 V a los 3,2 ms: {}", e[0].0);
    // con el umbral de 2,1 V y BOR activo
    let mut s = Supervisor::new(spec(), ramp(&[(0, 0.0), (10 * MS, 5.0)]));
    let e = run(&mut s, &cfg(BorMode::On, false, false), 12 * MS, 10 * US, never);
    assert!((4.2..4.22).contains(&e[0].0), "2,1 V a los 4,2 ms: {}", e[0].0);
}

#[test]
fn the_power_up_timer_adds_tpwrt_after_the_threshold() {
    let mut s = Supervisor::new(spec(), ramp(&[(0, 0.0), (10 * MS, 5.0)]));
    let e = run(&mut s, &cfg(BorMode::On, true, true), 100 * MS, 10 * US, never);
    assert_eq!(e.len(), 1);
    assert!((73.0..73.03).contains(&e[0].0), "8 ms + 65 ms: {}", e[0].0);
}

#[test]
fn the_power_up_timer_restarts_if_vdd_drops_while_waiting() {
    // sube a 5 V a los 1 ms, cae a 3 V entre 20 y 30 ms y vuelve a 5 V: la espera de 65 ms empieza de nuevo a los 30 ms
    let r = ramp(&[(0, 0.0), (MS, 5.0), (20 * MS, 5.0), (20 * MS + US, 3.0), (30 * MS, 3.0), (30 * MS + US, 5.0)]);
    let mut s = Supervisor::new(spec(), r);
    let e = run(&mut s, &cfg(BorMode::On, true, true), 120 * MS, 10 * US, never);
    assert_eq!(e.len(), 1);
    assert!((95.0..95.05).contains(&e[0].0), "30 ms + 65 ms: {}", e[0].0);
}

fn dip(depth: f64, width: u64) -> Ramp {
    // 5 V, cae a `depth` entre 10 y 10 ms + `width`, y vuelve
    ramp(&[(0, 5.0), (10 * MS, 5.0), (10 * MS + US, depth), (10 * MS + width, depth), (10 * MS + width + US, 5.0)])
}

#[test]
fn a_short_dip_below_vbor_does_not_reset_but_a_long_one_does() {
    let c = cfg(BorMode::On, true, false);
    // 50 µs < TBOR (100 µs): no pasa nada
    let mut s = Supervisor::new(spec(), dip(3.5, 50 * US));
    let all = run(&mut s, &c, 20 * MS, 5 * US, never);
    assert_eq!(all.len(), 1, "solo el encendido: {all:?}");
    // 150 µs > TBOR: brown-out, y al volver VDD sale del reset como BOR
    let mut s = Supervisor::new(spec(), dip(3.5, 150 * US));
    let all = run(&mut s, &c, 20 * MS, 5 * US, never);
    let kinds: Vec<_> = all.iter().map(|e| e.1).collect();
    assert_eq!(kinds, vec![PowerEvent::Release(ResetKind::Por), PowerEvent::BrownOut, PowerEvent::Release(ResetKind::Bor)]);
    assert!((10.1..10.12).contains(&all[1].0), "TBOR = 100 µs después de caer: {}", all[1].0);
    assert!((10.15..10.17).contains(&all[2].0), "sale cuando VDD sube: {}", all[2].0);
}

#[test]
fn a_dip_that_stays_above_vbor_is_ignored() {
    let c = cfg(BorMode::On, true, false);
    let mut s = Supervisor::new(spec(), dip(4.2, 5 * MS));
    assert_eq!(run(&mut s, &c, 30 * MS, 10 * US, never).len(), 1);
}

#[test]
fn after_a_brown_out_the_pwrt_runs_again() {
    let c = cfg(BorMode::On, true, true);
    // arranca a los 1 ms + 65 ms; a los 100 ms cae a 3 V durante 200 µs
    let r = ramp(&[(0, 5.0), (100 * MS, 5.0), (100 * MS + US, 3.0), (100 * MS + 200 * US, 3.0), (100 * MS + 201 * US, 5.0)]);
    let mut s = Supervisor::new(spec(), r);
    let all = run(&mut s, &c, 300 * MS, 10 * US, never);
    let kinds: Vec<_> = all.iter().map(|e| e.1).collect();
    assert_eq!(kinds, vec![PowerEvent::Release(ResetKind::Por), PowerEvent::BrownOut, PowerEvent::Release(ResetKind::Bor)]);
    assert!((65.0..65.02).contains(&all[0].0), "{}", all[0].0);
    assert!((165.2..165.23).contains(&all[2].0), "VDD vuelve a los 100,2 ms y el PWRT dura 65 ms: {}", all[2].0);
}

#[test]
fn losing_vdd_below_vpor_loses_everything_and_the_restart_is_a_por() {
    let c = cfg(BorMode::Off, true, false);
    let mut s = Supervisor::new(spec(), dip(1.0, MS));
    let kinds: Vec<_> = run(&mut s, &c, 20 * MS, 10 * US, never).iter().map(|e| e.1).collect();
    assert_eq!(kinds, vec![PowerEvent::Release(ResetKind::Por), PowerEvent::Lost, PowerEvent::Release(ResetKind::Por)]);
}

#[test]
fn without_bor_a_dip_between_vpor_and_vbor_does_not_reset() {
    let c = cfg(BorMode::Off, true, false);
    let mut s = Supervisor::new(spec(), dip(2.5, 5 * MS));
    assert_eq!(run(&mut s, &c, 30 * MS, 10 * US, never).len(), 1, "solo el encendido");
}

#[test]
fn the_bor_modes_decide_when_it_watches() {
    let bad = dip(3.0, 2 * MS);
    let count = |c: SupplyConfig, sleeping: bool| {
        let mut s = Supervisor::new(spec(), bad.clone());
        run(&mut s, &c, 30 * MS, 10 * US, move |_| sleeping).iter().filter(|e| e.1 == PowerEvent::BrownOut).count()
    };
    assert_eq!(count(cfg(BorMode::On, true, false), true), 1, "BOREN = 11 vigila también dormido");
    assert_eq!(count(cfg(BorMode::OnExceptSleep, true, false), false), 1);
    assert_eq!(count(cfg(BorMode::OnExceptSleep, true, false), true), 0, "BOREN = 10 no vigila dormido");
    assert_eq!(count(cfg(BorMode::Software(true), true, false), false), 1, "SBOREN = 1");
    assert_eq!(count(cfg(BorMode::Software(false), true, false), false), 0, "SBOREN = 0");
    assert_eq!(count(cfg(BorMode::Off, true, false), false), 0);
}

#[test]
fn two_short_dips_do_not_add_up_to_a_brown_out() {
    // 60 µs bajo VBOR, 20 µs arriba, otros 60 µs bajo: nunca 100 µs seguidos
    let c = cfg(BorMode::On, true, false);
    let r = ramp(&[(0, 5.0), (10 * MS, 5.0), (10 * MS + US, 3.0), (10 * MS + 61 * US, 3.0), (10 * MS + 62 * US, 5.0), (10 * MS + 82 * US, 5.0), (10 * MS + 83 * US, 3.0), (10 * MS + 143 * US, 3.0), (10 * MS + 144 * US, 5.0)]);
    let mut s = Supervisor::new(spec(), r);
    assert_eq!(run(&mut s, &c, 20 * MS, 5 * US, never).len(), 1, "solo el encendido");
}

#[test]
fn losing_power_while_held_after_a_brown_out_turns_the_restart_into_a_por() {
    let c = cfg(BorMode::On, true, false);
    // brown-out a 3 V durante 200 µs, luego VDD cae a 1 V (sin alimentación) y sube de nuevo
    let r = ramp(&[(0, 5.0), (10 * MS, 5.0), (10 * MS + US, 3.0), (10 * MS + 200 * US, 3.0), (10 * MS + 201 * US, 1.0), (12 * MS, 1.0), (12 * MS + US, 5.0)]);
    let mut s = Supervisor::new(spec(), r);
    let kinds: Vec<_> = run(&mut s, &c, 20 * MS, 10 * US, never).iter().map(|e| e.1).collect();
    assert_eq!(kinds, vec![PowerEvent::Release(ResetKind::Por), PowerEvent::BrownOut, PowerEvent::Release(ResetKind::Por)]);
}
