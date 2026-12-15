//! Dialecto PICAXE de PyxPic BASIC (`#picaxe 40X2`): aritmetica de izquierda a derecha en 16 bits y alias `bN`/`wN`/`bitN`. Cada programa se compara
//! entre el interprete de IR y el simulador.

use std::path::PathBuf;

use pyxpic_device::DevicePack;
use pyxpic_frontend::{analyze_in, Language};
use pyxpic_ir::{lower, verify, Machine};
use pyxpic_pic14::codegen::Compiled;
use pyxpic_pic14::sim::Sim;
use pyxpic_pic14::{compile, Options};

fn pack() -> DevicePack {
    DevicePack::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887")).unwrap()
}

const HEAD: &str = "#picaxe 40X2
#terminal 9600
DEVICE PIC16F887
";

fn diagnostics(src: &str) -> (bool, String) {
    let r = analyze_in(Language::Basic, src, &pack().target_profile());
    (r.program.is_some(), r.diagnostics.render(src, "t.bas"))
}

fn build(src: &str) -> (pyxpic_ir::Module, Compiled) {
    let r = analyze_in(Language::Basic, src, &pack().target_profile());
    let p = r.program.unwrap_or_else(|| panic!("frontend:\n{}\n{src}", r.diagnostics.render(src, "t.bas")));
    let m = lower(&p);
    verify(&m).unwrap_or_else(|e| panic!("IR invalida: {e:?}"));
    let c = compile(&m, &Options::default()).unwrap_or_else(|e| panic!("codegen: {e}\n{src}"));
    (m, c)
}

fn global(c: &Compiled, s: &Sim, name: &str) -> u16 {
    let g = c.globals.iter().find(|g| g.name == name).unwrap_or_else(|| panic!("no hay la global {name}"));
    let n = g.ty.bits().max(8) as usize / 8;
    (0..n).map(|i| (s.read(g.addr as usize + i) as u16) << (8 * i)).sum()
}

/// Corre el programa en el interprete de IR y en el simulador y devuelve cada variable pedida en los dos.
fn both(src: &str, names: &[&str], cycles: u64) -> Vec<(u16, u16)> {
    let (m, c) = build(src);
    let mut mach = Machine::new(&m);
    let _ = mach.run_main();
    let mut s = Sim::new(&c.image);
    s.run_until(cycles, |_| false);
    names
        .iter()
        .map(|n| {
            let g = m.globals.iter().position(|g| g.name == *n).unwrap_or_else(|| panic!("no hay la global {n}"));
            (mach.globals[g] as u16, global(&c, &s, n))
        })
        .collect()
}

fn run(body: &str, names: &[&str]) -> Vec<u16> {
    let src = format!(
        "{HEAD}main:
{body}
end
"
    );
    both(&src, names, 20000)
        .into_iter()
        .map(|(i, s)| {
            assert_eq!(
                i, s,
                "interprete y simulador difieren en:
{src}"
            );
            s
        })
        .collect()
}

#[test]
fn words_alias_the_same_bytes() {
    assert_eq!(run("w0 = 258", &["b0", "b1"]), [2, 1]);
    assert_eq!(
        run(
            "b2 = 7
b3 = 1
w5 = w1 + 0
b11 = b2",
            &["b2", "b3", "b11"]
        ),
        [7, 1, 7]
    );
    // w1 = b3:b2
    assert_eq!(
        run(
            "b2 = 255
b3 = 1
b4 = 0
w2 = w1 + 1",
            &["b4", "b5"]
        ),
        [0, 2]
    );
}

#[test]
fn arithmetic_goes_left_to_right_in_16_bits() {
    assert_eq!(run("b0 = 2 + 3 * 4", &["b0"]), [20]);
    assert_eq!(run("b0 = 10 - 2 - 3", &["b0"]), [5]);
    // el resultado se trunca al destino, y los intermedios no pierden bits
    assert_eq!(run("b0 = 200 + 100", &["b0"]), [44]);
    assert_eq!(
        run(
            "b1 = 100
b0 = b1 * 4 / 2",
            &["b0"]
        ),
        [200]
    );
    assert_eq!(run("w0 = 300 * 300", &["b0", "b1"]), [0x90, 0x5F]);
    assert_eq!(run("b0 = 17 // 5", &["b0"]), [2]);
    assert_eq!(run("b0 = 1 | 2 << 2", &["b0"]), [12]);
}

#[test]
fn constant_expressions_wrap_in_16_bits_like_the_same_expression_with_variables() {
    // 3 - 5 = 65534 en 16 bits; en un byte queda 254 (antes era el error PYB0040)
    assert_eq!(run("b0 = 3 - 5", &["b0"]), [254]);
    assert_eq!(run("w0 = 3 - 5", &["b0", "b1"]), [0xFE, 0xFF]);
    // el intermedio 300 * 300 = 90000 da la vuelta a 24464 antes de dividir: 244
    assert_eq!(run("w0 = 300 * 300 / 100", &["b0", "b1"]), [244, 0]);
    assert_eq!(run("b0 = -1", &["b0"]), [255]);
    // la misma expresion con variables da lo mismo
    assert_eq!(run("w1 = 300\nw0 = w1 * 300 / 100", &["b0", "b1"]), [244, 0]);
}

#[test]
fn bits_alias_the_first_four_bytes() {
    assert_eq!(
        run(
            "bit0 = 1
bit9 = 1
bit31 = 1",
            &["b0", "b1", "b3"]
        ),
        [1, 2, 128]
    );
    assert_eq!(
        run(
            "b0 = 255
bit3 = 0
b1 = bit2 + bit3",
            &["b0", "b1"]
        ),
        [247, 1]
    );
    assert_eq!(
        run(
            "b2 = 1
bit1 = b2
bit2 = b2 + 4",
            &["b0"]
        ),
        [6]
    );
}

#[test]
fn inc_dec_and_symbols_of_words_and_bits() {
    assert_eq!(
        run(
            "b0 = 255
b1 = 0
inc w0
dec b3
inc b2",
            &["b0", "b1", "b3", "b2"]
        ),
        [0, 1, 255, 1]
    );
    assert_eq!(
        run(
            "symbol total = w1
symbol flag = bit4
total = 513
flag = 1",
            &["b2", "b3", "b0"]
        ),
        [1, 2, 16]
    );
}

#[test]
fn rejects_a_bit_loop_counter_and_an_unknown_chip() {
    let (ok, msg) = diagnostics(&format!(
        "{HEAD}main:
for bit0 = 1 to 3
next bit0
end
"
    ));
    assert!(!ok && msg.contains("PYB0122"), "{msg}");
    let (ok, msg) = diagnostics(
        "#picaxe 99X9
main:
end
",
    );
    assert!(!ok && msg.contains("PYB0120"), "{msg}");
}

#[test]
fn a_bit_cannot_receive_the_result_of_a_command_and_the_m2_chips_have_28_bytes() {
    for body in ["readadc 0, bit3", "read 0, bit3", "serrxd(bit0)"] {
        let (ok, msg) = diagnostics(&format!("{HEAD}main:
{body}
end
"));
        assert!(!ok && msg.contains("PYB0124"), "{body}
{msg}");
    }
    // un byte si
    let (ok, msg) = diagnostics(&format!("{HEAD}main:
readadc 0, b0
end
"));
    assert!(ok, "{msg}");
    // un 14M2 no tiene b28 ni w14, un 40X2 si
    let m2 = |v: &str| diagnostics(&format!("#picaxe 14M2
DEVICE PIC16F887
main:
{v} = 1
end
"));
    let (ok, msg) = m2("b27");
    assert!(ok, "{msg}");
    let (ok, msg) = m2("b28");
    assert!(!ok && msg.contains("b0 a b27, w0 a w13"), "{msg}");
    let (ok, msg) = diagnostics(&format!("{HEAD}main:
b55 = 1
w27 = 2
end
"));
    assert!(ok, "{msg}");
}

#[test]
fn pyxpic_basic_keeps_its_own_rules() {
    // sin #picaxe: precedencia normal y b28 no existe
    let src = "DEVICE PIC16F887
CLOCK INTERNAL 4 MHZ
main:
b0 = 2 + 3 * 4
end
";
    assert_eq!(both(src, &["b0"], 20000)[0], (14, 14));
    let (ok, _) = diagnostics(
        "DEVICE PIC16F887
CLOCK INTERNAL 4 MHZ
main:
b40 = 1
end
",
    );
    assert!(!ok);
}

#[test]
fn a_word_loop_counter_and_word_arguments_work_because_words_are_real_variables() {
    assert_eq!(run("for w1 = 1 to 300
next w1", &["w1", "b2", "b3"]), [301, 45, 1]);
    assert_eq!(run("w0 = 1000
w1 = w0 / 7", &["w1"]), [142]);
}

#[test]
fn bytes_and_words_share_one_ram_address_in_the_image() {
    let (m, c) = build(&format!("{HEAD}main:
w1 = 513
b2 = 9
end
"));
    assert_eq!(m.overlays.len(), 2);
    let addr = |n: &str| c.globals.iter().find(|g| g.name == n).unwrap_or_else(|| panic!("falta {n}")).addr;
    assert_eq!((addr("b2"), addr("b3")), (addr("w1"), addr("w1") + 1));
    // una sola reserva: w1 ocupa 2 bytes y los bytes no suman otros 2
    let (_, c2) = build(&format!("{HEAD}main:
w1 = 513
end
"));
    assert_eq!(c.ram_bytes, c2.ram_bytes);
}


fn uart(src: &str) -> (u32, u32) {
    let (_, c) = build(src);
    let u = c.uart.expect("el programa usa la UART");
    (u.baud, u.fosc_hz)
}

#[test]
fn the_factory_clock_and_the_sertxd_speed_follow_the_chip_and_the_first_setfreq() {
    let tx = "sertxd(\"x\")
end
";
    // sin SETFREQ: 8 MHz y 9600 baudios en un X2; 4 MHz y 4800 en un M2
    assert_eq!(uart(&format!("#picaxe 40X2
DEVICE PIC16F887
main:
{tx}")), (9600, 8_000_000));
    assert_eq!(uart(&format!("#picaxe 14M2
DEVICE PIC16F887
main:
{tx}")), (4800, 4_000_000));
    // un SETFREQ constante como primera instruccion fija el reloj de arranque (y se quita)
    assert_eq!(uart(&format!("#picaxe 40X2
DEVICE PIC16F887
setfreq m4
main:
{tx}")), (4800, 4_000_000));
    // un CLOCK declarado manda sobre el reloj de fabrica: 16 MHz dan 19200 baudios
    assert_eq!(uart(&format!("#picaxe 40X2
DEVICE PIC16F887
CLOCK CRYSTAL 16MHZ
main:
{tx}")), (19200, 16_000_000));
    // un BAUD explicito manda
    assert_eq!(uart(&format!("#picaxe 40X2
DEVICE PIC16F887
BAUD 19200
main:
{tx}")).0, 19200);
}

#[test]
fn a_later_setfreq_warns_that_the_timing_does_not_follow_it() {
    let (ok, msg) = diagnostics(&format!("{HEAD}main:
high B.0
setfreq m4
pause 10
end
"));
    assert!(ok && msg.contains("PYB0123"), "ok={ok} msg={msg}");
    let (ok, msg) = diagnostics(&format!("{HEAD}setfreq m4
main:
pause 10
end
"));
    assert!(ok && !msg.contains("PYB0123"), "{msg}");
}

#[test]
fn the_shared_example_runs_and_sends_the_counter_over_the_uart() {
    let src = format!(
        "{HEAD}symbol LED = B.0
symbol contador = b0
setfreq m8
main:
    high LED
    pause 500
    low LED
    pause 500
    inc contador
    sertxd(\"Contador: \", #contador, 13, 10)
    goto main
"
    );
    let (_, c) = build(&src);
    let mut s = Sim::new(&c.image);
    s.run_until(8_000_000, |sim| sim.uart_tx.len() >= 26);
    let text: String = s.uart_tx.iter().map(|(b, _)| *b as char).collect();
    assert!(text.starts_with("Contador: 1\r\nContador: 2\r\n"), "{text:?}");
}

#[test]
fn the_picaxe_flow_commands_compile() {
    for body in [
        "symbol x = b0
main:
 inc x
 if x < 10 then main
 if x = 10 then done
 high B.1
done:
 end
",
        "main:
 for b0 = 1 to 10
  toggle B.2
  pause 100
 next b0
 end
",
        "main:
 gosub blink
 gosub blink
 end
blink:
 high B.0
 pause 10
 low B.0
 return
",
        "main:
 do
  inc b0
 loop until b0 = 5
 do while b1 < 3
  inc b1
 loop
 end
",
        "main:
 if b0 = 0 then
  high B.0
 else
  low B.0
 endif
 end
",
        "main:
 input C.0
 output B.0
 readadc 0, b0
 b1 = b0 + 1
 end
",
    ] {
        let (ok, msg) = diagnostics(&format!("{HEAD}{body}"));
        assert!(ok, "{body}
{msg}");
    }
}
