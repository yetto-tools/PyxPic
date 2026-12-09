//! Device Packs desde un `.atpack` de Microchip: `pyxpic device from-dfp` y la generación al vuelo (con caché) cuando falta `devices/<chip>/`.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const EDC: &str = include_str!("../../pyxpic-dfp/tests/fixtures/PIC16F999.PIC");

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

/// Una carpeta de trabajo con un `.atpack` sintético (el EDC de prueba de `pyxpic-dfp`) y una caché propia.
fn workspace(name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("pyxpic-dfp-cli-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let packs = root.join("packs");
    std::fs::create_dir_all(&packs).unwrap();
    let mut z = zip::ZipWriter::new(std::fs::File::create(packs.join("Microchip.PIC16Fxxx_DFP.1.9.176.atpack")).unwrap());
    let opts = zip::write::SimpleFileOptions::default();
    z.start_file("edc/PIC16F999.PIC", opts).unwrap();
    z.write_all(EDC.as_bytes()).unwrap();
    z.finish().unwrap();
    (root.clone(), packs, root.join("cache"))
}

fn run(cwd: &Path, packs: &Path, cache: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pyxpic"))
        .current_dir(cwd)
        .env_remove("PYXPIC_DEVICES")
        .env("PYXPIC_DFP", packs)
        .env("PYXPIC_CACHE", cache)
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn from_dfp_lists_and_writes_the_device_packs_of_an_atpack() {
    let (root, packs, cache) = workspace("from");
    let o = run(&root, &packs, &cache, &["device", "from-dfp", packs.to_str().unwrap(), "--list"]);
    assert!(o.status.success(), "{}", text(&o));
    assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), "PIC16F999");
    let out = root.join("out");
    let o = run(&root, &packs, &cache, &["device", "from-dfp", packs.to_str().unwrap(), "16f999", "--out", out.to_str().unwrap()]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(out.join("pic16f999").join("device.json").is_file());
    // el pack generado es válido para el compilador
    let o = run(&root, &packs, &cache, &["device", "validate", out.join("pic16f999").to_str().unwrap()]);
    assert!(o.status.success() && text(&o).contains("PIC16F999"), "{}", text(&o));
    // no se sobrescribe sin --force
    let o = run(&root, &packs, &cache, &["device", "from-dfp", packs.to_str().unwrap(), "PIC16F999", "--out", out.to_str().unwrap()]);
    assert!(!o.status.success() && text(&o).contains("--force"), "{}", text(&o));
    let o = run(&root, &packs, &cache, &["device", "from-dfp", packs.to_str().unwrap(), "PIC16F999", "--out", out.to_str().unwrap(), "--force"]);
    assert!(o.status.success(), "{}", text(&o));
    // un PIC que el .atpack no trae
    let o = run(&root, &packs, &cache, &["device", "from-dfp", packs.to_str().unwrap(), "PIC16F000", "--out", out.to_str().unwrap()]);
    assert!(!o.status.success() && text(&o).contains("no esta en este DFP"), "{}", text(&o));
}

#[test]
fn a_pic_without_a_device_pack_folder_is_generated_on_the_fly_from_the_atpack() {
    let (root, packs, cache) = workspace("jit");
    let src = "from pyxpic.device import PIC16F999\nfrom pyxpic.periph.gpio import RA0\n\ndef main() -> None:\n    RA0.output()\n    while True:\n        RA0.toggle()\n";
    std::fs::write(root.join("p.py"), src).unwrap();
    let o = run(&root, &packs, &cache, &["check", "p.py"]);
    let t = text(&o);
    // el pack se generó y es válido: el análisis llega hasta el backend, que no conoce un PIC inventado (PYP2900); no hay "desconocido" ni "no es valido"
    assert!(t.contains("PYP2900") && !t.contains("desconocido") && !t.contains("no es valido"), "el pack no se generó al vuelo o no es válido: {t}");
    // quedó en la caché, con la marca que lo invalida si cambia el .atpack
    let dir = cache.join("dfp").join("pic16f999");
    assert!(dir.join("device.json").is_file() && dir.join(".stamp").is_file(), "{t}");
    let stamp_before = std::fs::read_to_string(dir.join(".stamp")).unwrap();
    let modified = std::fs::metadata(dir.join("device.json")).unwrap().modified().unwrap();
    // la segunda vez se reutiliza (no se vuelve a escribir)
    let o = run(&root, &packs, &cache, &["check", "p.py"]);
    assert!(text(&o).contains("PYP2900"), "{}", text(&o));
    assert_eq!(std::fs::metadata(dir.join("device.json")).unwrap().modified().unwrap(), modified, "se regeneró sin necesidad");
    assert_eq!(std::fs::read_to_string(dir.join(".stamp")).unwrap(), stamp_before);
    // sin .atpack ni carpeta de packs el PIC sigue siendo desconocido
    let empty = root.join("vacia");
    std::fs::create_dir_all(&empty).unwrap();
    let o = run(&root, &empty, &root.join("cache2"), &["check", "p.py"]);
    assert!(text(&o).contains("desconocido"), "{}", text(&o));
}
