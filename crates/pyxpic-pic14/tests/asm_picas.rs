//! `pyxpic asm` contra PIC-AS real (#66): la imagen completa de cada caso, y las diferencias que se mantienen a proposito.
//! Se omite si no se indican `PYXPIC_TEST_PIC_AS` (ruta de `pic-as`) y `PYXPIC_TEST_XC8_DFP` (carpeta `xc8` del DFP PIC16Fxxx).
//! Las mismas reglas, sin XC8, estan en `asm.rs`. Medido con XC8 4.00 y DFP PIC16Fxxx 1.9.176.
//!
//! ```text
//! cargo test -p pyxpic-pic14 --test asm_picas -- --nocapture
//! ```

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;

use pyxpic_device::DevicePack;
use pyxpic_pic14::{assemble_with, AsmEnv};

/// Cuerpos que van dentro de un psect absoluto en 0: PIC-AS y `pyxpic asm` deben dar la misma imagen.
const SAME: &[&str] = &[
    "    addwf 0x20\n    andwf 0x20,w\n    comf 0x20,f\n    decf 0x20,0\n    decfsz 0x20,1\n    incf 0x20,W\n    incfsz 0x20,F\n    iorwf 0x20\n    movf 0x20,w\n    rlf 0x20\n    rrf 0x20\n    subwf 0x20\n    swapf 0x20\n    xorwf 0x20",
    "    movwf 0x7F\n    clrf 0\n    bcf 0x20,0\n    bsf 0x20,7\n    btfsc 0x20,3\n    btfss 0x20,4",
    "    addlw 255\n    andlw -1\n    iorlw -128\n    movlw 0\n    retlw 1\n    sublw 2\n    xorlw 3",
    "    call 0x7FF\n    goto 0\n    goto $\n    goto $+1",
    "    clrw\n    clrwdt\n    nop\n    retfie\n    return\n    sleep",
    "    DW 0x1F, 1Fh, 0FFh, 101B, 0b101, 17o, 17q, $1F, 'A'",
    "    DW 5 + 1 * 2, 2 * 3 + 4, 10 - 2 - 3, 100 / 10 * 2, 2 + 12 mod 5",
    "    DW 1 << 2 + 1, 2 + 3 << 1, 8 >> 1 * 2, 6 | 3 & 1, 12 & 5 + 1, 1 | 2 + 4",
    "    DW 1 + 1 = 2, 4 & 1 < 2, low 0x1234 + 1, high 0x1234 + 0x100, (not 0) & 0x3FFF",
    "    DB 1,2,3\n    DB \"AB\",0\ntabla:\n    retlw 1\n    retlw low tabla\n    retlw high tabla",
    "A EQU 5\nA EQU 5\nB SET 1\nB SET B+1\n    movlw A+B\n    ORG 8\n    goto $",
    "uno: dos: nop\n    goto dos\n    DS 3\n    goto uno",
    "N EQU 3\nIF N > 2\n    movlw 1\nELSE\n    movlw 2\nENDIF\n#define K 7\n#ifdef K\n    movlw K\n#elif 1\n    movlw 1\n#endif",
    "m MACRO v\n    LOCAL aqui\naqui:\n    movlw v\n    goto aqui\nENDM\n    m 1\n    m 2\nREPT 2\n    nop\nENDM\nIRP n,1Ah,2Bh\n    DW n\nENDM\nIRPC c,AB\n    DB 'c'\nENDM",
    "    BANKSEL 0x20\n    BANKSEL 0xA0\n    BANKSEL 0x120\n    BANKSEL 0x1A0\n    BANKISEL 0x120",
    "    PAGESEL 0x10\n    PAGESEL 0x810\n    PAGESEL 0x1010\n    PAGESEL 0x1810\n    PAGESEL $",
    "    fcall 0x810\n    fcall $",
    "#include <xc.inc>\n    DW PORTA, TRISD, ANSELH, OSCCON, TXSTA, EECON2, INDF, STATUS_RP0_POSN, STATUS_Z_POSN\n    btfss RB5\n    BANKSEL TRISA\n    movwf BANKMASK(TRISA)",
];

/// Archivos con psects reubicables, con sus opciones `-Wl`.
const PSECTS: &[(&str, &[&str])] = &[
    ("PSECT resetVec,class=CODE,delta=2\n    goto main\nPSECT a,class=CODE,delta=2\nmain: goto main\n", &["-presetVec=0h", "-pa=10h"]),
    ("PSECT a,class=CODE,delta=2\n    nop\nPSECT b,class=CODE,delta=2\n    sleep\nPSECT a\n    clrw\n", &["-pa=10h", "-pb=20h"]),
    ("PSECT a,class=CODE,delta=2\n    fcall 0x10\n    ljmp 0x10\n    ljmp $\n", &["-pa=800h"]),
];

/// Psects sin `-p` (o con solo parte colocada): la colocacion tiene que ser la de PIC-AS (#94).
const UNPLACED: &[(&str, &[&str])] = &[
    ("PSECT a,class=CODE,delta=2\n    DW 1\nPSECT b,class=CODE,delta=2\n    DW 2,2\nPSECT c,class=CODE,delta=2\n    DW 3,3,3\n", &[]),
    ("PSECT z,class=CODE,delta=2\n    DW 3,3\nPSECT a,class=CODE,delta=2\n    DW 1,1\nPSECT m,class=CODE,delta=2\n    DW 2,2\n", &[]),
    ("PSECT reset_vec,class=CODE,delta=2\n    DW 1,1\nPSECT intentry,class=CODE,delta=2\n    DW 2,2,2\nPSECT x,class=CODE,delta=2\n    DW 3,3,3,3\n", &[]),
    ("PSECT a,class=CODE,delta=2\n    REPT 0x500\n    DW 1\n    ENDM\nPSECT b,class=CODE,delta=2\n    REPT 0x600\n    DW 2\n    ENDM\nPSECT c,class=CODE,delta=2\n    REPT 0x700\n    DW 3\n    ENDM\n", &[]),
    ("PSECT a,class=CODE,delta=2,reloc=16\n    DW 1,1,1\nPSECT b,class=CODE,delta=2\n    DW 2,2,2,2,2\n", &[]),
    ("PSECT rv,class=CODE,delta=2\n    DW 1,1\nPSECT iv,class=CODE,delta=2\n    DW 2,2,2\nPSECT x,class=CODE,delta=2\n    DW 3,3,3,3\nPSECT y,class=CODE,delta=2\n    DW 4\n", &["-prv=0h", "-piv=4h"]),
    ("PSECT rv,class=CODE,delta=2\n    DW 1,1\nPSECT x,class=CODE,delta=2\n    DW 3,3,3,3\n", &["-prv=0h"]),
    ("PSECT a,class=CODE,delta=2\n    DW 1,1\nPSECT b,class=CODE,delta=2\n    DW 2,2,2\nPSECT c,class=CODE,delta=2\n    DW 3,3,3,3\n", &["-pa=10h"]),
    ("PSECT a,class=CODE,delta=2\n    DW 1,1\nPSECT b,class=CODE,delta=2\n    DW 2,2,2\n", &["-pa=900h"]),
    ("PSECT r,class=RAM,space=1,delta=1\ng: DS 40\nPSECT s,class=BANK0,space=1,delta=1\nch: DS 2\nPSECT t,class=BANK0,space=1,delta=1\ngr: DS 5\nPSECT u,class=BANK1,space=1,delta=1\nu1: DS 3\nPSECT c,class=CODE,delta=2\n    DW g, ch, gr, u1\n", &["-pc=0h"]),
];

/// Casos que PIC-AS acepta truncando en silencio y `pyxpic asm` rechaza a proposito.
const STRICTER: &[&str] = &["    movlw 256", "    goto 0x800", "    movwf 0x80", "    DW 0x4000", "    DB 256"];

/// `CONFIG` repetido o solapado: los dos lo aceptan con la misma imagen, o los dos lo rechazan.
const CONFIG_AGREE: &[&str] = &[
    "CONFIG WDTE = OFF\nCONFIG WDTE = OFF",
    "CONFIG CONFIG1 = 0x20D4\nCONFIG WDTE = OFF",
    "CONFIG WDTE = OFF\nCONFIG CONFIG1 = 0x20D4",
    "CONFIG WDTE = OFF\nCONFIG WDTE = ON",
    "CONFIG CONFIG1 = 0x20D4\nCONFIG WDTE = ON",
    "CONFIG WDTE = ON\nCONFIG CONFIG1 = 0x20D4",
    "CONFIG IDLOC0 = 1\nCONFIG IDLOC0 = 2",
    "CONFIG NOPE = ON",
    "CONFIG WDTE = MAYBE",
];

/// Bytes de un Intel HEX por direccion.
fn image(hex: &str) -> BTreeMap<u32, u8> {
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
    bytes
}

#[test]
fn assembles_the_same_image_as_pic_as() {
    let (Ok(pic_as), Ok(dfp)) = (std::env::var("PYXPIC_TEST_PIC_AS"), std::env::var("PYXPIC_TEST_XC8_DFP")) else {
        eprintln!("omitida: indica PYXPIC_TEST_PIC_AS y PYXPIC_TEST_XC8_DFP");
        return;
    };
    let pack = DevicePack::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887")).unwrap();
    let temp = std::env::temp_dir().join(format!("pyxpic-picas-{}", std::process::id()));
    let mut differences = Vec::new();

    // (fuente, opciones -Wl, Some(true) = misma imagen; Some(false) = solo PIC-AS lo acepta; None = lo que haga PIC-AS)
    let mut cases: Vec<(String, Vec<&str>, Option<bool>)> = SAME.iter().map(|body| (absolute(body), vec![], Some(true))).collect();
    cases.extend(CONFIG_AGREE.iter().map(|body| (absolute(&format!("{body}\n    nop")), vec![], None)));
    cases.extend(PSECTS.iter().chain(UNPLACED).map(|(body, link)| (format!("PROCESSOR 16F887\n{body}    END\n"), link.to_vec(), Some(true))));
    cases.extend(STRICTER.iter().map(|body| (absolute(body), vec![], Some(false))));

    for (n, (source, link, same)) in cases.iter().enumerate() {
        let dir = temp.join(n.to_string());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("t.S"), source).unwrap();
        let mut env = AsmEnv::from_pack(&pack);
        env.add_link_options(&link.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap();
        let ours = assemble_with(source, &env).ok().map(|a| image(&a.image.to_intel_hex(16)));
        let output = Command::new(&pic_as)
            .current_dir(&dir)
            .args(["-mcpu=16F887".to_string(), format!("-mdfp={dfp}")])
            .args(link.iter().map(|l| format!("-Wl,{l}")))
            .args(["-o", "t.elf", "t.S"])
            .output()
            .unwrap();
        let theirs = output.status.success().then(|| std::fs::read_to_string(dir.join("t.hex")).ok()).flatten().map(|h| image(&h));
        let ok = match same {
            Some(true) => ours.is_some() && ours == theirs,
            Some(false) => ours.is_none() && theirs.is_some(),
            None => ours == theirs,
        };
        if !ok {
            differences.push(format!("{source}\n  pyxpic: {}\n  pic-as: {}", describe(&ours), describe(&theirs)));
        }
    }
    let _ = std::fs::remove_dir_all(&temp);
    eprintln!("{} casos comparados con PIC-AS", cases.len());
    assert!(differences.is_empty(), "{} de {}:\n{}", differences.len(), cases.len(), differences.join("\n"));
}

fn absolute(body: &str) -> String {
    let include = if body.starts_with("#include") { "#include <xc.inc>\n" } else { "" };
    let body = body.strip_prefix("#include <xc.inc>\n").unwrap_or(body);
    format!("PROCESSOR 16F887\n{include}PSECT t,class=CODE,delta=2,abs\n    ORG 0\n{body}\n    END\n")
}

fn describe(image: &Option<BTreeMap<u32, u8>>) -> String {
    image.as_ref().map_or_else(|| "error".into(), |m| format!("{:x?}", m.iter().take(40).collect::<Vec<_>>()))
}

/// Todos los nombres de `<xc.inc>` del DFP (#93): cada simbolo vale lo mismo y cada macro de bit da la misma instruccion que en PIC-AS.
#[test]
fn every_xc_inc_name_of_the_dfp_assembles_like_pic_as() {
    let (Ok(pic_as), Ok(dfp)) = (std::env::var("PYXPIC_TEST_PIC_AS"), std::env::var("PYXPIC_TEST_XC8_DFP")) else {
        eprintln!("omitida: indica PYXPIC_TEST_PIC_AS y PYXPIC_TEST_XC8_DFP");
        return;
    };
    for device in ["16F887", "16F876A", "16F628A"] {
        let pack = DevicePack::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../../devices/pic{}", device.to_lowercase()))).unwrap();
        let names = pack.xc_inc.as_ref().expect("el pack trae xc_inc.json");
        let mut src = format!("PROCESSOR {device}\n#include <xc.inc>\nPSECT v,class=CODE,delta=2,abs\n");
        for (name, value) in &names.symbols {
            if (0..=0x3FFF).contains(value) {
                src.push_str(&format!("    DW {name}\n"));
            }
        }
        for (name, body) in &names.macros {
            src.push_str(&if body.contains(',') { format!("    btfss {name}\n") } else { format!("    DW {name}\n") });
        }
        src.push_str("    END\n");
        let env = AsmEnv::from_pack(&pack);
        let ours = assemble_with(&src, &env).unwrap_or_else(|e| panic!("{device}: {} errores, p. ej. {:?}", e.len(), &e[..e.len().min(5)]));
        let temp = std::env::temp_dir().join(format!("pyxpic-xcinc-{}-{device}", std::process::id()));
        std::fs::create_dir_all(&temp).unwrap();
        std::fs::write(temp.join("a.s"), &src).unwrap();
        let out = Command::new(&pic_as).current_dir(&temp).arg(format!("-mcpu={device}")).arg(format!("-mdfp={dfp}")).args(["-xassembler-with-cpp", "a.s", "-o", "a.hex"]).output().unwrap();
        assert!(out.status.success(), "{device}: PIC-AS fallo:\n{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        let theirs = image(&std::fs::read_to_string(temp.join("a.hex")).unwrap());
        let mine = image(&ours.image.to_intel_hex(16));
        let first = theirs.iter().find(|(a, v)| mine.get(a) != Some(v)).map(|(a, _)| a / 2);
        assert!(theirs == mine, "{device}: la imagen difiere; primera palabra distinta: {first:?}");
        eprintln!("{device}: {} simbolos y {} macros iguales", names.symbols.len(), names.macros.len());
    }
}
