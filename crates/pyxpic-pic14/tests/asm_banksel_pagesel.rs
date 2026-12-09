//! BANKSEL, BANKISEL, PAGESEL, FCALL y LJMP ocupan en cada PIC lo mismo que en `pic-as` (4.00, comprobado con 12F675, 12F635, 16F628A, 16F873A,
//! 16F876A y 16F887): los PIC de 2 bancos solo tienen RP0 y no tienen IRP; los de una sola pagina de programa (hasta 2048 palabras) no
//! necesitan PCLATH; con dos paginas solo se usa PCLATH<3>.

use pyxpic_pic14::{assemble_with, AsmEnv};

const BCF_RP1: u16 = 0x1303;
const BCF_RP0: u16 = 0x1283;
const BSF_RP0: u16 = 0x1683;
const BCF_IRP: u16 = 0x1383;
const BSF_IRP: u16 = 0x1783;
const BCF_PCLATH3: u16 = 0x118A;
const BSF_PCLATH3: u16 = 0x158A;
const BCF_PCLATH4: u16 = 0x120A;

fn words(src: &str, banks: u32, program_words: u32) -> Vec<u16> {
    let env = AsmEnv { banks, program_words, ..AsmEnv::default() };
    let src = format!("PSECT t,class=CODE,delta=2,abs\n ORG 0\n {src}\n END\n");
    let a = assemble_with(&src, &env).unwrap_or_else(|e| panic!("{e:?}\n{src}"));
    (0..16).map_while(|i| a.image.get(i)).collect()
}

#[test]
fn four_banks_and_four_pages_use_both_bits() {
    // 16F876A y 16F887: 4 bancos y 8K palabras
    assert_eq!(words("BANKSEL 0x20", 4, 0x2000), [BCF_RP1, BCF_RP0]);
    assert_eq!(words("BANKSEL 0xA0", 4, 0x2000), [BCF_RP1, BSF_RP0]);
    assert_eq!(words("BANKISEL 0x20", 4, 0x2000), [BCF_IRP]);
    assert_eq!(words("BANKISEL 0x120", 4, 0x2000), [BSF_IRP]);
    assert_eq!(words("PAGESEL 0x0000", 4, 0x2000), [BCF_PCLATH4, BCF_PCLATH3]);
    assert_eq!(words("PAGESEL 0x0800", 4, 0x2000), [BCF_PCLATH4, BSF_PCLATH3]);
}

#[test]
fn two_banks_only_have_rp0_and_no_irp() {
    // 12F675, 12F683, 16F84A y 16F630: BANKS=2 en el .ini de XC8
    assert_eq!(words("BANKSEL 0x20", 2, 0x400), [BCF_RP0]);
    assert_eq!(words("BANKSEL 0xA0", 2, 0x400), [BSF_RP0]);
    assert!(words("BANKISEL 0x20", 2, 0x400).is_empty());
    assert!(words("BANKISEL 0x120", 2, 0x400).is_empty());
}

#[test]
fn a_single_page_needs_no_pclath() {
    // hasta 2048 palabras (12F675, 16F628A): PAGESEL no genera nada y FCALL y LJMP son un CALL y un GOTO
    for program in [0x400, 0x800] {
        assert!(words("PAGESEL 0x0000", 4, program).is_empty(), "{program}");
        assert_eq!(words("FCALL 0x10", 4, program), [0x2010], "{program}");
        assert_eq!(words("LJMP 0x10", 4, program), [0x2810], "{program}");
    }
}

#[test]
fn two_pages_only_use_pclath3() {
    // 16F873A y 16F737: 4K palabras
    assert_eq!(words("PAGESEL 0x0000", 4, 0x1000), [BCF_PCLATH3]);
    assert_eq!(words("PAGESEL 0x0800", 4, 0x1000), [BSF_PCLATH3]);
    assert_eq!(words("PAGESEL 0x0FFF", 4, 0x1000), [BSF_PCLATH3]);
    // FCALL a la pagina 1 desde la pagina 0: selecciona, llama y vuelve a seleccionar la pagina actual
    assert_eq!(words("FCALL 0x900", 4, 0x1000), [BSF_PCLATH3, 0x2100, BCF_PCLATH3]);
    assert_eq!(words("LJMP 0x900", 4, 0x1000), [BSF_PCLATH3, 0x2900, BCF_PCLATH3]);
}
