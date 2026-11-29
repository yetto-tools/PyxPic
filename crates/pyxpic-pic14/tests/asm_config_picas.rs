//! `CONFIG` contra PIC-AS real (#67). Se omite si no se indican `PYXPIC_TEST_PIC_AS` (ruta de `pic-as`) y
//! `PYXPIC_TEST_XC8_DFP` (carpeta `xc8` del DFP PIC16Fxxx), como las demas comparaciones con XC8.
//!
//! ```text
//! cargo test -p pyxpic-pic14 --test asm_config_picas -- --nocapture
//! ```

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use pyxpic_device::DevicePack;
use pyxpic_pic14::{assemble_with, AsmEnv};

/// Palabras 0x2000..0x2010 de un Intel HEX.
fn config_words(hex: &str) -> BTreeMap<u32, u16> {
    let mut bytes = BTreeMap::new();
    let mut upper = 0u32;
    for line in hex.lines().filter(|l| l.starts_with(':')) {
        let byte = |i: usize| u8::from_str_radix(&line[i..i + 2], 16).unwrap();
        let (count, address) = (byte(1) as usize, u32::from(byte(3)) << 8 | u32::from(byte(5)));
        match byte(7) {
            0 => bytes.extend((0..count).map(|i| ((upper << 16) + address + i as u32, byte(9 + 2 * i)))),
            4 => upper = u32::from(byte(9)) << 8 | u32::from(byte(11)),
            _ => {}
        }
    }
    (0x2000u32..0x2010).filter_map(|a| Some((a, u16::from(*bytes.get(&(a * 2))?) | u16::from(*bytes.get(&(a * 2 + 1))?) << 8))).collect()
}

#[test]
fn config_matches_pic_as_for_every_field_name_and_limit() {
    let (Ok(pic_as), Ok(dfp)) = (std::env::var("PYXPIC_TEST_PIC_AS"), std::env::var("PYXPIC_TEST_XC8_DFP")) else {
        eprintln!("omitida: indica PYXPIC_TEST_PIC_AS y PYXPIC_TEST_XC8_DFP");
        return;
    };
    let devices = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices");
    let temp = std::env::temp_dir().join(format!("pyxpic-config-picas-{}", std::process::id()));
    std::fs::create_dir_all(&temp).unwrap();
    let mut differences = Vec::new();
    let mut total = 0;
    for device in ["16F887", "16F876A", "16F628A"] {
        let pack = DevicePack::load(&devices.join(format!("pic{}", device.to_lowercase()))).unwrap();
        let env = AsmEnv::from_pack(&pack);
        let mut cases = vec![String::new(), "CONFIG IDLOC0 = 0x41".to_string()];
        for word in &pack.config.words {
            cases.extend(["0", "0x3FFF", "0x4000", "0xFFFF", "0x1234"].map(|v| format!("CONFIG {} = {v}", word.name)));
            for field in &word.fields {
                // los nombres del pack que PIC-AS tambien admite (los demas tienen un alias) y los alias
                let renamed: Vec<&String> = field.aliases.values().collect();
                cases.extend(field.names.iter().filter(|(_, v)| field.name != "FOSC" || !renamed.contains(v)).map(|(n, _)| format!("CONFIG {} = {n}", field.name)));
                cases.extend(field.aliases.keys().map(|n| format!("CONFIG {} = {n}", field.name)));
                let limit = 1u32 << field.bit_count();
                cases.extend([0, 1, limit - 1, limit, 0x10, 0x100].map(|v| format!("CONFIG {} = {v:#x}", field.name)));
            }
        }
        for case in cases {
            total += 1;
            let source = format!("PROCESSOR {device}\n{case}\nPSECT t,class=CODE,delta=2,abs\n    ORG 0\n    nop\n    END\n");
            let ours = assemble_with(&source, &env).ok().map(|a| config_words(&a.image.to_intel_hex(16)));
            let (file, hex) = (temp.join("t.S"), temp.join("t.hex"));
            std::fs::write(&file, &source).unwrap();
            let _ = std::fs::remove_file(&hex);
            let output = Command::new(&pic_as).current_dir(&temp).args([format!("-mcpu={device}"), format!("-mdfp={dfp}"), "-o".into(), "t.elf".into()]).arg(&file).output().unwrap();
            let theirs = output.status.success().then(|| std::fs::read_to_string(Path::new(&hex)).ok()).flatten().map(|h| config_words(&h));
            if ours != theirs {
                differences.push(format!("{device} `{case}`: pyxpic {ours:x?} / pic-as {theirs:x?}"));
            }
        }
    }
    let _ = std::fs::remove_dir_all(&temp);
    eprintln!("{total} casos comparados con PIC-AS");
    assert!(differences.is_empty(), "{} de {total}:\n{}", differences.len(), differences.join("\n"));
}
