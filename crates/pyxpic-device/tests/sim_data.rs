//! Datos del simulador: `simregs.json`, `electrical.json` y `errata.json` de `devices/<chip>/`.
//! Cada valor eléctrico debe llevar su cita (documento y página); un archivo sin cita falla aquí.

use std::path::PathBuf;

use pyxpic_device::{parse_hex, Cite, ElectricalSpec, ErrataFile, Erratum, SimRegisters};

fn devices() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices")
}

/// Las carpetas de `devices/` que tienen el archivo dado.
fn chips_with(file: &str) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(devices()).unwrap().flatten().map(|e| e.path()).filter(|p| p.join(file).is_file()).collect();
    v.sort();
    v
}

#[test]
fn every_simregs_json_loads_and_validates() {
    let dirs = chips_with("simregs.json");
    assert!(dirs.len() >= 9, "faltan simregs.json: solo {}", dirs.len());
    for d in dirs {
        let s = SimRegisters::load(&d).unwrap_or_else(|e| panic!("{}: {e}", d.display()));
        let errs = s.validate();
        assert!(errs.is_empty(), "{}: {errs:#?}", d.display());
    }
}

#[test]
fn simregs_cover_the_three_architectures_of_the_first_chips() {
    let load = |c: &str| SimRegisters::load(&devices().join(c)).unwrap_or_else(|e| panic!("{c}: {e}"));
    for (chip, arch) in [
        ("pic10f200", "16c5x"),
        ("pic10f202", "16c5x"),
        ("pic10f206", "16c5x"),
        ("pic12f675", "16xxxx"),
        ("pic12f683", "16xxxx"),
        ("pic16f628a", "16xxxx"),
        ("pic16f887", "16xxxx"),
        ("pic18f45k22", "18xxxx"),
        ("pic18f2550", "18xxxx"),
    ] {
        assert_eq!(load(chip).arch, arch, "{chip}");
    }
}

#[test]
fn reset_values_differ_between_por_and_mclr_as_in_the_datasheet() {
    let s = SimRegisters::load(&devices().join("pic16f887")).unwrap();
    let status = s.get("STATUS").unwrap();
    // DS40001291H, tabla de registros: STATUS 0001 1xxx tras POR; tras MCLR solo cambian Z, DC y C
    assert_eq!(status.por, "00011xxx");
    assert_eq!(status.mclr, "000qquuu");
    assert_eq!(status.address_value(), Some(0x3));
    // TMR0 tras POR es desconocido; tras MCLR no cambia
    let tmr0 = s.get("TMR0").unwrap();
    assert_eq!((tmr0.por.as_str(), tmr0.mclr.as_str()), ("xxxxxxxx", "uuuuuuuu"));
    // PCLATH y bit no implementado
    assert_eq!(s.get("PCLATH").unwrap().impl_value(), 0x1F);
}

#[test]
fn baseline_registers_without_data_address_are_listed_apart() {
    let s = SimRegisters::load(&devices().join("pic10f200")).unwrap();
    let names: Vec<&str> = s.core_registers.iter().map(|r| r.name.as_str()).collect();
    assert!(names.contains(&"OPTION_REG") && names.contains(&"TRISIO"), "{names:?}");
    // un baseline no tiene bancos de datos de verdad: STATUS en 0x03, GPIO en 0x06
    assert_eq!(s.get("GPIO").unwrap().address_value(), Some(0x6));
    assert_eq!(s.stack_levels, 2);
    assert_eq!(parse_hex(&s.program_end), Some(0x100));
}

#[test]
fn pic18_registers_carry_access_bits_and_joined_pairs() {
    let s = SimRegisters::load(&devices().join("pic18f45k22")).unwrap();
    assert_eq!(s.stack_levels, 31);
    let rcon = s.get("RCON").unwrap();
    assert_eq!((rcon.por.as_str(), rcon.mclr.as_str(), rcon.access.as_str()), ("01-11100", "01-uqquu", "nn-nrrnn"));
    assert!(s.joined.iter().any(|j| j.name == "TMR1" && j.parts.len() == 2));
}

#[test]
fn every_electrical_json_has_a_citation_for_each_value() {
    let dirs = chips_with("electrical.json");
    assert!(dirs.len() >= 2, "faltan electrical.json");
    for d in dirs {
        let e = ElectricalSpec::load(&d).unwrap_or_else(|e| panic!("{}: {e}", d.display()));
        let errs = e.validate();
        assert!(errs.is_empty(), "{}: {errs:#?}", d.display());
        for (k, p) in &e.params {
            assert!(!p.cite.doc.is_empty() && p.cite.page > 0, "{}: {k}", d.display());
        }
    }
}

#[test]
fn a_value_without_citation_is_rejected() {
    // sin `cite` el archivo ni siquiera carga (campo obligatorio); con página 0 carga pero no valida
    let sin_cita = r#"{"schema_version":1,"chip":"X","doc":"D","params":{"abs_max.vdd_v":{"unit":"V","max":6.5}}}"#;
    assert!(serde_json::from_str::<ElectricalSpec>(sin_cita).is_err());
    let pagina_cero = r#"{"schema_version":1,"chip":"X","doc":"D","params":{"abs_max.vdd_v":{"unit":"V","max":6.5,"cite":{"doc":"D","page":0}}}}"#;
    let e: ElectricalSpec = serde_json::from_str(pagina_cero).unwrap();
    assert!(e.validate().iter().any(|m| m.contains("sin cita")));
    let sin_valor = r#"{"schema_version":1,"chip":"X","doc":"D","params":{"k":{"unit":"V","cite":{"doc":"D","page":3}}}}"#;
    let e: ElectricalSpec = serde_json::from_str(sin_valor).unwrap();
    assert!(e.validate().iter().any(|m| m.contains("sin ningún valor")));
}

#[test]
fn pic16f887_electrical_matches_what_pins_json_already_said() {
    // pins.json trae a mano el mismo bloque (DS40001291H p.239, p.245): los dos deben coincidir
    let e = ElectricalSpec::load(&devices().join("pic16f887")).unwrap();
    let p = |k: &str| e.param(k).unwrap_or_else(|| panic!("falta {k}"));
    assert_eq!(p("abs_max.pin_sink_ma").max, Some(25.0));
    assert_eq!(p("abs_max.pin_source_ma").max, Some(25.0));
    assert_eq!(p("abs_max.i_vss_ma").max, Some(95.0));
    assert_eq!(p("abs_max.i_vdd_ma").max, Some(95.0));
    assert_eq!(p("abs_max.iik_ma").max, Some(20.0));
    assert_eq!(p("dc.vol_v").max, Some(0.6));
    assert_eq!(p("dc.voh_drop_v").max, Some(0.7));
    assert_eq!(p("dc.cio_pf").max, Some(50.0));
    assert_eq!((p("dc.ipur_ua").min, p("dc.ipur_ua").typ, p("dc.ipur_ua").max), (Some(50.0), Some(250.0), Some(400.0)));
    assert_eq!(p("abs_max.vdd_v").cite, Cite { doc: "DS40001291H".into(), page: 239, table: Some("17.0 Absolute Maximum Ratings".into()) });
}

#[test]
fn errata_files_validate_and_filter_by_silicon_revision() {
    for d in chips_with("errata.json") {
        let f = ErrataFile::load(&d).unwrap_or_else(|e| panic!("{}: {e}", d.display()));
        let errs = f.validate();
        assert!(errs.is_empty(), "{}: {errs:#?}", d.display());
    }
    let cite = Cite { doc: "DS".into(), page: 1, table: None };
    let mk = |id: &str, revs: &[&str]| Erratum {
        id: id.into(),
        module: "ADC".into(),
        title: "t".into(),
        revisions: revs.iter().map(|r| r.to_string()).collect(),
        summary: "s".into(),
        workaround: None,
        effect: None,
        cite: cite.clone(),
    };
    let f = ErrataFile { schema_version: 1, chip: "X".into(), doc: "DS".into(), errata: vec![mk("ADC-1", &["A2"]), mk("ADC-2", &["*"]), mk("ADC-3", &["A3"])] };
    let ids: Vec<&str> = f.for_revision("A2").map(|e| e.id.as_str()).collect();
    assert_eq!(ids, ["ADC-1", "ADC-2"]);
    assert!(f.validate().is_empty());
}
