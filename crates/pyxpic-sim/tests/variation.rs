//! La variación por chip (M3f): cada parámetro sorteado dentro del datasheet, reproducible y con flujos independientes.
use pyxpic_device::{Cite, ElectricalSpec, Param};
use pyxpic_sim::pin::PinSpec;
use pyxpic_sim::variation::{sample, ChipVariation};
use std::path::PathBuf;

fn spec() -> ElectricalSpec {
    ElectricalSpec::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887")).unwrap()
}
fn param(min: Option<f64>, typ: Option<f64>, max: Option<f64>) -> Param {
    Param { unit: "x".into(), min, typ, max, conditions: None, cite: Cite { doc: "T".into(), page: 1, table: None } }
}

#[test]
fn the_same_seed_gives_the_same_chip_and_other_seeds_give_other_chips() {
    let s = spec();
    let a = ChipVariation::draw(&s, 42);
    let b = ChipVariation::draw(&s, 42);
    assert_eq!(a.get("reset.twdt_ms"), b.get("reset.twdt_ms"));
    assert_eq!(a.get("osc.lfintosc_khz"), b.get("osc.lfintosc_khz"));
    assert_ne!(a.get("reset.twdt_ms"), ChipVariation::draw(&s, 43).get("reset.twdt_ms"));
}

#[test]
fn every_drawn_value_stays_inside_the_datasheet_range() {
    let s = spec();
    for seed in 0..300u64 {
        let v = ChipVariation::draw(&s, seed);
        for (k, p) in s.params.iter().filter(|(k, _)| !k.starts_with("abs_max.") && !k.starts_with("thermal.")) {
            let x = v.get(k).unwrap_or_else(|| panic!("{k}"));
            if let Some(lo) = p.min {
                assert!(x >= lo - 1e-12, "{k} {x} < {lo}");
            }
            if let Some(hi) = p.max {
                assert!(x <= hi + 1e-12, "{k} {x} > {hi}");
            }
        }
    }
}

#[test]
fn limits_are_not_drawn() {
    let v = ChipVariation::draw(&spec(), 1);
    assert_eq!(v.get("abs_max.vdd_v"), None);
    assert_eq!(v.get("thermal.tj_max_c"), None);
}

#[test]
fn a_parameter_does_not_depend_on_the_others() {
    // el mismo parámetro da lo mismo se sortee solo o dentro del chip entero, y quitar otro no lo mueve
    let mut s = spec();
    let alone = sample(&s.params["osc.lfintosc_khz"], "osc.lfintosc_khz", 7);
    assert_eq!(ChipVariation::draw(&s, 7).get("osc.lfintosc_khz"), Some(alone));
    s.params.remove("reset.twdt_ms");
    assert_eq!(ChipVariation::draw(&s, 7).get("osc.lfintosc_khz"), Some(alone));
    // y dos claves con el mismo rango no dan el mismo valor
    let p = param(Some(0.0), Some(5.0), Some(10.0));
    assert_ne!(sample(&p, "a", 1), sample(&p, "b", 1));
}

#[test]
fn a_range_with_min_and_max_is_centred_on_the_typical() {
    let p = param(Some(10.0), Some(16.0), Some(29.0));
    let n = 4000;
    let xs: Vec<f64> = (0..n).map(|s| sample(&p, "twdt", s)).collect();
    let mean = xs.iter().sum::<f64>() / n as f64;
    assert!((mean - 16.0).abs() < 0.15, "media {mean}");
    // σ = 19/6 = 3,17 (algo menos por el recorte del lado de 6 unidades)
    let sd = (xs.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n as f64).sqrt();
    assert!((2.2..3.3).contains(&sd), "σ {sd}");
    assert!(xs.iter().any(|x| *x < 12.0) && xs.iter().any(|x| *x > 20.0), "usa el rango");
    // sin típico, el centro es el punto medio
    let q = param(Some(40.0), None, Some(140.0));
    let m = (0..n).map(|s| sample(&q, "k", s)).sum::<f64>() / n as f64;
    assert!((m - 90.0).abs() < 1.5, "{m}");
}

#[test]
fn one_sided_ranges_follow_their_rules() {
    let n = 2000;
    // típico y máx: nunca por debajo del típico
    let p = param(None, Some(1.0), Some(2.0));
    assert!((0..n).all(|s| (1.0..=2.0).contains(&sample(&p, "a", s))));
    // típico y mín: nunca por encima
    let p = param(Some(0.0), Some(1.0), None);
    assert!((0..n).all(|s| (0.0..=1.0).contains(&sample(&p, "a", s))));
    // solo máx: entre la mitad y el máx
    let p = param(None, None, Some(0.6));
    let xs: Vec<f64> = (0..n).map(|s| sample(&p, "a", s)).collect();
    assert!(xs.iter().all(|x| (0.3..=0.6).contains(x)));
    assert!(xs.iter().any(|x| *x < 0.35) && xs.iter().any(|x| *x > 0.55));
    // solo mín: entre mín y 1,5·mín
    let p = param(Some(100.0), None, None);
    assert!((0..n).all(|s| (100.0..=150.0).contains(&sample(&p, "a", s))));
    // solo típico
    assert_eq!(sample(&param(None, Some(3.0), None), "a", 9), 3.0);
}

#[test]
fn the_chip_pin_scales_with_its_drawn_vol_and_leakage() {
    let s = spec();
    let base = PinSpec::from_spec(&s).unwrap();
    let v = ChipVariation::draw(&s, 5);
    let p = v.pin_spec(&base, &s);
    // VOL de este chip con 8,5 mA = el VOL sorteado
    let vol = v.get("dc.vol_v").unwrap();
    assert!((p.driver_volts(false, 4.5, 8.5e-3) - vol).abs() < 1e-9, "{} vs {vol}", p.driver_volts(false, 4.5, 8.5e-3));
    let drop = v.get("dc.voh_drop_v").unwrap();
    assert!((p.driver_volts(true, 4.5, 3.0e-3) - (4.5 - drop)).abs() < 1e-9);
    assert!(vol <= 0.6 && vol >= 0.3, "{vol}");
    assert!((p.leak_a() - v.get("dc.iil_io_ua").unwrap() * 1e-6).abs() < 1e-15);
    assert!((p.pullup_ohms().unwrap() - 5.0 / (v.get("dc.ipur_ua").unwrap() * 1e-6)).abs() < 1e-3);
    // los límites absolutos no cambian
    assert_eq!(p.sink_max_a, base.sink_max_a);
}
