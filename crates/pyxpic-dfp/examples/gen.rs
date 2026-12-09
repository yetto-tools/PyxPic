//! cargo run -p pyxpic-dfp --example gen -- <atpack|carpeta> <salida> [PIC...|--all]
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut dfp = pyxpic_dfp::Dfp::open(&PathBuf::from(&args[0])).expect("DFP");
    let out = PathBuf::from(&args[1]);
    let chips: Vec<String> = if args.get(2).map(|s| s.as_str()) == Some("--all") { dfp.chips().into_keys().collect() } else { args[2..].iter().map(|c| c.to_uppercase()).collect() };
    let (mut ok, mut skipped) = (0, 0);
    for chip in chips {
        match dfp.generate(&chip, &out.join(chip.to_lowercase())) {
            Ok(_) => ok += 1,
            Err(e) => {
                skipped += 1;
                eprintln!("{chip}: {e}");
            }
        }
    }
    println!("generados {ok}, rechazados {skipped}");
}
