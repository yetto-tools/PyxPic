//! Con los `.atpack` de `~/.mchp_packs` (sin ellos no se prueba nada): el pack del PIC18F2550 se genera solo y es valido.

use pyxpic_device::DevicePack;

#[test]
fn el_pack_del_18f2550_sale_del_atpack_y_es_valido() {
    let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) else { return };
    let Ok(mut dfp) = pyxpic_dfp::Dfp::open(&std::path::Path::new(&home).join(".mchp_packs")) else { return };
    if !dfp.chips().contains_key("PIC18F2550") {
        return;
    }
    let out = std::env::temp_dir().join(format!("pyxpic-pic18-{}", std::process::id()));
    dfp.generate("PIC18F2550", &out).unwrap();
    let pack = DevicePack::load(&out).unwrap();
    assert_eq!(pack.validate(), Vec::<String>::new());
    assert_eq!((pack.memory.program.words, pack.memory.data.ram_bytes, pack.memory.data.common.end.0), (16384, 2048, 0x5F));
}
