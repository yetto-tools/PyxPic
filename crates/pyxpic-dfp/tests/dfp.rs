//! El generador de Device Packs desde un EDC. Usa un EDC mínimo con la estructura del real (atributos con prefijo `edc:`) y un `.atpack` sintético;
//! con un `.atpack` de verdad (`PYXPIC_TEST_ATPACK`) también comprueba chips reales.

use std::io::Write;
use std::path::PathBuf;

use pyxpic_dfp::{build, BuiltPack, Dfp};
use serde_json::Value;

const EDC: &str = include_str!("fixtures/PIC16F999.PIC");

fn files(xml: &str) -> BuiltPack {
    build(xml, "Microchip.PIC16Fxxx_DFP.1.9.176.atpack", Default::default()).unwrap_or_else(|e| panic!("{e}"))
}

fn get<'a>(p: &'a BuiltPack, name: &str) -> &'a Value {
    &p.files.iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("falta {name}")).1
}

#[test]
fn builds_every_file_of_a_device_pack_from_an_edc() {
    let p = files(EDC);
    let names: Vec<&str> = p.files.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["device.json", "memory.json", "pins.json", "config.json", "registers.json", "peripherals.json"]);
    let device = get(&p, "device.json");
    assert_eq!(device["name"], "PIC16F999");
    assert_eq!(device["family"], "PIC16 mid-range (PIC14)");
    assert_eq!(device["peripherals"]["eeprom_bytes"], 128);
    let memory = get(&p, "memory.json");
    assert_eq!(memory["program"]["words"], 2048);
    assert_eq!(memory["program"]["stack_levels"], 8);
    assert_eq!(memory["data"]["banks"], 2);
    // el banco 1 repite la RAM común del banco 0 (shadowidref): solo cuenta una vez
    assert_eq!(memory["data"]["ram_bytes"], 80);
    assert_eq!(memory["data"]["common"]["mirrors"], serde_json::json!(["0x0A0"]));
    assert_eq!(memory["data"]["bank_select"]["bits"], serde_json::json!(["RP0", "RP1"]));
    assert_eq!(memory["data"]["gpr"][0]["start"], "0x020");
}

#[test]
fn registers_keep_their_bits_addresses_and_mirrors() {
    let p = files(EDC);
    let regs = get(&p, "registers.json")["registers"].as_array().unwrap();
    let find = |n: &str| regs.iter().find(|r| r["name"] == n).unwrap_or_else(|| panic!("falta {n}"));
    // nPD -> PD, nTO -> TO: el nombre de un bit es un identificador como en el datasheet
    assert_eq!(find("STATUS")["bits"], serde_json::json!(["C", "DC", "Z", "PD", "TO", "RP0", "RP1", "IRP"]));
    assert_eq!(find("STATUS")["por"], "0001 1xxx");
    assert_eq!(find("PORTA")["bits"][1], "RA1");
    assert_eq!(find("TRISA")["addresses"], serde_json::json!(["0x085"]));
    // el espejo de PORTA en 0x80..0x83 repite las direcciones del mismo desplazamiento en el banco que cita
    assert_eq!(find("STATUS")["addresses"], serde_json::json!(["0x003", "0x083"]));
}

#[test]
fn pins_get_port_bit_functions_and_renamed_functions() {
    let p = files(EDC);
    let pins = &get(&p, "pins.json")["packages"][0];
    assert_eq!(pins["name"], "PDIP5");
    let pins = pins["pins"].as_array().unwrap();
    assert_eq!(pins[0]["name"], "RA0");
    assert_eq!(pins[0]["port"], "A");
    assert_eq!(pins[0]["bit"], 0);
    assert_eq!(pins[0]["functions"], serde_json::json!(["T0CKI"]));
    assert_eq!(pins[4]["name"], "VSS");
    assert_eq!(pins[1]["name"], "VDD");
    assert_eq!(pins[1]["power"], true);
    // MCLR y VPP juntos: la pata es solo de entrada; nMCLR se llama MCLR
    assert_eq!(pins[2]["input_only"], true);
    assert_eq!(pins[2]["functions"], serde_json::json!(["MCLR", "VPP"]));
    // CLKI se llama CLKIN y un pin sin puerto toma el nombre de su primera función
    assert_eq!(pins[3]["name"], "OSC1");
    assert_eq!(pins[3]["functions"], serde_json::json!(["OSC1", "CLKIN"]));
}

#[test]
fn config_words_values_and_hidden_fields() {
    let p = files(EDC);
    let word = &get(&p, "config.json")["words"][0];
    assert_eq!(word["address"], "0x2007");
    assert_eq!(word["default"], "0x3FFF");
    let fields = word["fields"].as_array().unwrap();
    // el campo Reserved no se ofrece
    assert_eq!(fields.iter().map(|f| f["name"].as_str().unwrap()).collect::<Vec<_>>(), ["FOSC", "WDTE"]);
    let fosc = &fields[0];
    assert_eq!(fosc["lsb"], 0);
    assert_eq!(fosc["width"], 2);
    assert_eq!(fosc["names"]["XT"], "1");
    // una descripción vacía usa el nombre; los valores sin nombre dicen que el EDC no los describe
    assert_eq!(fosc["values"]["2"], "HS");
    assert_eq!(fosc["values"]["0"], "sin descripcion en el EDC");
    // WDTE va después de FOSC (el EDC no da posiciones: se reparten en orden)
    assert_eq!(fields[1]["lsb"], 2);
    assert_eq!(get(&p, "config.json")["id_locations"].as_array().unwrap().len(), 4);
}

#[test]
fn peripherals_are_deduced_from_registers_and_pins() {
    let p = files(EDC);
    let per = get(&p, "peripherals.json")["peripherals"].as_array().unwrap();
    let names: Vec<&str> = per.iter().map(|x| x["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"TIMER0") && names.contains(&"EEPROM") && names.contains(&"OSCILLATOR") && names.contains(&"PROGRAMMING"), "{names:?}");
    // sin T1CON ni ADCON0 no hay TIMER1 ni ADC
    assert!(!names.contains(&"TIMER1") && !names.contains(&"ADC"), "{names:?}");
}

#[test]
fn only_mid_range_and_baseline_are_accepted() {
    // PIC18 (y cualquier otra arquitectura) se rechaza
    let other = EDC.replace(r#"edc:arch="16xxxx""#, r#"edc:arch="18xxxx""#);
    let e = build(&other, "x.atpack", Default::default()).err().expect("debe rechazarse");
    assert!(e.contains("18xxxx") && e.contains("baseline"), "{e}");
    // el baseline sale con palabra de 12 bits, el reset en la ultima palabra y TRIS/OPTION en direcciones ocultas
    let base = EDC.replace(r#"edc:arch="16xxxx""#, r#"edc:arch="16c5x""#);
    let p = build(&base, "x.atpack", Default::default()).expect("el baseline se admite");
    let mem = get(&p, "memory.json");
    assert_eq!(mem["program"]["word_bits"], 12);
    assert_eq!(get(&p, "device.json")["cpu"]["core"], "baseline12");
    assert_eq!(get(&p, "config.json")["word_bits"], 12);
    let regs: Vec<&str> = get(&p, "registers.json")["registers"].as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap()).collect();
    assert!(regs.contains(&"OPTION_REG") && regs.contains(&"TRISIO"), "{regs:?}");
}

#[test]
fn the_oscillator_calibration_comes_from_the_ini_of_xc8() {
    // sin OSCCON y con FOSC INTRCIO el pack trae oscillator.json; con OSCHOW=RETLW en el .ini, la calibración de fábrica
    let xml = EDC.replace(
        r#"<edc:DCRFieldSemantic edc:cname="XT" edc:desc="XT oscillator" edc:when="(field &amp; 0x3) == 0x1"/>"#,
        r#"<edc:DCRFieldSemantic edc:cname="XT" edc:desc="XT oscillator" edc:when="(field &amp; 0x3) == 0x1"/><edc:DCRFieldSemantic edc:cname="INTRCIO" edc:desc="" edc:when="(field &amp; 0x3) == 0x3"/>"#,
    );
    let mut ini = std::collections::BTreeMap::new();
    ini.insert("OSCHOW".to_string(), "RETLW".to_string());
    ini.insert("OSCCAL".to_string(), "90".to_string());
    ini.insert("ROMSIZE".to_string(), "400".to_string());
    let p = build(&xml, "x.atpack", ini).unwrap();
    let osc = get(&p, "oscillator.json");
    assert_eq!(osc["internal"]["fosc"], "INTRCIO");
    assert_eq!(osc["internal"]["calibration"], serde_json::json!({"how": "retlw", "register": "OSCCAL", "address": "0x90", "word": "0x3FF"}));
    // sin OSCHOW no hay calibración
    let p = build(&xml, "x.atpack", Default::default()).unwrap();
    assert!(get(&p, "oscillator.json")["internal"].get("calibration").is_none());
}

#[test]
fn a_synthetic_atpack_is_read_and_generated_to_a_folder() {
    let dir = std::env::temp_dir().join(format!("pyxpic-dfp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pack = dir.join("Microchip.PIC16Fxxx_DFP.1.9.176.atpack");
    let mut z = zip::ZipWriter::new(std::fs::File::create(&pack).unwrap());
    let opts = zip::write::SimpleFileOptions::default();
    z.start_file("edc/PIC16F999.PIC", opts).unwrap();
    z.write_all(EDC.as_bytes()).unwrap();
    z.start_file("xc8/pic/dat/ini/16f999.ini", opts).unwrap();
    z.write_all(b"# comentario\n[16F999]\nARCH=PIC14\nROMSIZE=800\nOSCCAL=90\n").unwrap();
    z.start_file("xc8/pic/include/proc/pic16f999.h", opts).unwrap();
    z.write_all(b"extern volatile unsigned char PORTA __at(0x005);\n").unwrap();
    z.start_file("xc8/pic/include/proc/pic16f999.inc", opts).unwrap();
    z.write_all(b"PORTA equ 05h\n#define PORTA_RA0_POSN 0\n#define BANKMASK(x) x\n").unwrap();
    z.finish().unwrap();
    // desde el .atpack y desde la carpeta que lo contiene
    for source in [pack.clone(), dir.clone()] {
        let mut dfp = Dfp::open(&source).unwrap();
        assert_eq!(dfp.chips().keys().collect::<Vec<_>>(), ["PIC16F999"]);
        assert_eq!(dfp.ini("PIC16F999").get("ROMSIZE").map(String::as_str), Some("800"));
    }
    let out = dir.join("out");
    let mut dfp = Dfp::open(&pack).unwrap();
    let g = dfp.generate("pic16f999", &out).unwrap();
    for f in ["device.json", "memory.json", "pins.json", "config.json", "registers.json", "peripherals.json", "mpasm.json", "xc_inc.json", "include/pic16f999.h"] {
        assert!(out.join(f).is_file(), "falta {f}: {:?}", g.files);
    }
    // los nombres de PIC-AS salen del .inc y los de MPASM del EDC
    let inc: Value = serde_json::from_str(&std::fs::read_to_string(out.join("xc_inc.json")).unwrap()).unwrap();
    assert_eq!(inc["symbols"]["PORTA"], 5);
    assert_eq!(inc["macros"]["PORTA_RA0_POSN"], "0");
    assert!(inc["macros"].get("BANKMASK").is_none(), "BANKMASK lo define el ensamblador");
    assert_eq!(inc["source"], "Microchip PIC16Fxxx_DFP 1.9.176, xc8/pic/include/proc/pic16f999.inc; Copyright (c) Microchip Technology Inc.");
    let mpasm: Value = serde_json::from_str(&std::fs::read_to_string(out.join("mpasm.json")).unwrap()).unwrap();
    assert_eq!(mpasm["config"]["_WDTE_OFF"]["setting"], "WDTE");
    assert!(dfp.generate("PIC16F000", &out).unwrap_err().contains("no esta en este DFP"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn real_chips_of_an_installed_atpack_generate_valid_packs() {
    let Some(path) = std::env::var_os("PYXPIC_TEST_ATPACK").map(PathBuf::from) else {
        eprintln!("omitida: indica PYXPIC_TEST_ATPACK con un .atpack de gama media (p. ej. PIC16Fxxx_DFP)");
        return;
    };
    let mut dfp = Dfp::open(&path).unwrap();
    let chips: Vec<String> = dfp.chips().into_keys().collect();
    let (mut ok, mut rejected) = (0, 0);
    for chip in chips {
        let (xml, origin) = dfp.read_edc(&chip).unwrap();
        match build(&xml, &origin, dfp.ini(&chip)) {
            Ok(p) => {
                ok += 1;
                assert!(get(&p, "memory.json")["program"]["words"].as_i64().unwrap() > 0, "{chip}");
                assert!(get(&p, "pins.json")["packages"][0]["pin_count"].as_i64().unwrap() >= 6, "{chip}");
            }
            Err(e) => {
                rejected += 1;
                assert!(e.contains("arquitectura"), "{chip}: {e}");
            }
        }
    }
    assert!(ok > 0, "ningun chip de gama media ({rejected} rechazados)");
}

// ------------------------------------------------------------------ simregs.json (simulador): cualquier arquitectura

#[test]
fn simregs_keep_por_mclr_access_and_impl_of_a_midrange_edc() {
    let v = pyxpic_dfp::build_simregs(EDC, "Microchip.PIC16Fxxx_DFP.1.9.176.atpack").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(v["arch"], "16xxxx");
    assert_eq!(v["name"], "PIC16F999");
    let regs = v["registers"].as_array().unwrap();
    let status = regs.iter().find(|r| r["name"] == "STATUS").unwrap();
    assert_eq!(status["por"], "00011xxx");
    assert_eq!(status["mclr"].as_str().unwrap().len(), 8);
    assert_eq!(status["access"].as_str().unwrap().len(), 8);
    assert!(status["impl"].as_str().unwrap().starts_with("0x"));
}

#[test]
fn simregs_accept_baseline_and_pic18_but_reject_unknown_architectures() {
    let baseline = r#"<?xml version="1.0"?>
<edc:PIC xmlns:edc="http://crownking/edc" edc:arch="16c5x" edc:name="PIC10F999">
  <edc:ProgramSpace><edc:CodeSector edc:beginaddr="0x0" edc:endaddr="0x100" edc:issection="true" edc:regionid="page" edc:sectionname="PROG"/></edc:ProgramSpace>
  <edc:DataSpace edc:endaddr="0x20"><edc:RegardlessOfMode>
    <edc:SFRDataSector edc:bank="0x0" edc:beginaddr="0x0" edc:endaddr="0x8" edc:regionid="sfrs">
      <edc:SFRDef edc:access="----rnnn" edc:impl="0xf" edc:mclr="----uuuu" edc:name="GPIO" edc:nzwidth="0x8" edc:por="----xxxx" edc:_addr="0x6"><edc:SFRModeList/></edc:SFRDef>
    </edc:SFRDataSector>
    <edc:SFRDef edc:access="----nnnn" edc:impl="0xff" edc:mclr="----1111" edc:name="TRISIO" edc:nzwidth="0x8" edc:por="----1111"><edc:SFRModeList/></edc:SFRDef>
  </edc:RegardlessOfMode></edc:DataSpace>
  <edc:MemTraits edc:hwstackdepth="2"/>
</edc:PIC>"#;
    let v = pyxpic_dfp::build_simregs(baseline, "x.atpack").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(v["arch"], "16c5x");
    assert_eq!(v["stack_levels"], 2);
    assert_eq!(v["registers"][0]["address"], "0x6");
    assert_eq!(v["registers"][0]["access"], "----rnnn");
    // TRIS no tiene dirección de datos: va en core_registers
    assert_eq!(v["core_registers"][0]["name"], "TRISIO");
    assert_eq!(v["core_registers"][0]["mclr"], "----1111");

    let pic18 = baseline.replace("16c5x", "18xxxx").replace("PIC10F999", "PIC18F999");
    assert_eq!(pyxpic_dfp::build_simregs(&pic18, "x").unwrap()["arch"], "18xxxx");
    let err = pyxpic_dfp::build_simregs(&baseline.replace("16c5x", "32bit"), "x").unwrap_err();
    assert!(err.contains("32bit"), "{err}");
}
