use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::ExitCode;

use pyxpic_pic14::Image;
use pyxpic_sim::circuit::{CircuitBuilder, NetId, Part, GND};
use pyxpic_sim::time::SimTime;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Montage {
    schema_version: u32,
    device: String,
    seed: u64,
    duration_ps: u64,
    sample_period_ps: u64,
    nets: Vec<String>,
    power: Power,
    pins: BTreeMap<String, String>,
    parts: Vec<Component>,
    i2c: Option<I2c>,
    #[serde(default)]
    watch: BTreeMap<String, u16>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Power {
    vdd: String,
    idd_run_a: f64,
    off_ohms: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct I2c {
    sda: String,
    scl: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Component {
    name: String,
    part: Model,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Model {
    Supply {
        net: String,
        volts: f64,
        ohms: f64,
    },
    Resistor {
        a: String,
        b: String,
        ohms: f64,
        #[serde(default)]
        tolerance: f64,
    },
    Capacitor {
        a: String,
        b: String,
        farads: f64,
        #[serde(default)]
        esr: f64,
    },
    Load {
        net: String,
        steps: Vec<(u64, f64)>,
    },
    Led {
        anode: String,
        cathode: String,
        vf: f64,
        if_a: f64,
        max_a: f64,
    },
    Button {
        a: String,
        b: String,
        on_ohms: f64,
        #[serde(default)]
        pressed: bool,
    },
}

fn positive(n: f64, param: &str) -> Result<f64, String> {
    if n.is_finite() && n > 0.0 {
        Ok(n)
    } else {
        Err(format!("{param} debe ser positivo y finito"))
    }
}

fn nonnegative(n: f64, param: &str) -> Result<f64, String> {
    if n == 0.0 {
        Ok(n)
    } else {
        positive(n, param)
    }
}

fn net(nets: &BTreeMap<String, NetId>, name: &str) -> Result<NetId, String> {
    nets.get(name).copied().ok_or_else(|| format!("red desconocida: {name}"))
}

impl Component {
    fn build(self, nets: &BTreeMap<String, NetId>) -> Result<(Part, bool), String> {
        let n = |s: &str| net(nets, s);
        let name = self.name;
        let mut pressed = false;
        let part = match self.part {
            Model::Supply { net, volts, ohms } => Part::Supply { name, net: n(&net)?, volts: nonnegative(volts, "volts")?, ohms: nonnegative(ohms, "ohms")?, ramp: None },
            Model::Resistor { a, b, ohms, tolerance } => {
                if !(0.0..1.0).contains(&tolerance) {
                    return Err("tolerance debe estar en [0, 1)".into());
                }
                Part::Resistor { name, a: n(&a)?, b: n(&b)?, ohms: positive(ohms, "ohms")?, tol: tolerance }
            }
            Model::Capacitor { a, b, farads, esr } => Part::Capacitor { name, a: n(&a)?, b: n(&b)?, farads: positive(farads, "farads")?, esr: nonnegative(esr, "esr")? },
            Model::Load { net, steps } => {
                if steps.is_empty() || steps.windows(2).any(|w| w[0].0 >= w[1].0) {
                    return Err("steps requiere instantes estrictamente crecientes".into());
                }
                let steps = steps.into_iter().map(|(ps, amps)| Ok((SimTime(ps), nonnegative(amps, "amperios")?))).collect::<Result<_, String>>()?;
                Part::Load { name, net: n(&net)?, steps }
            }
            Model::Led { anode, cathode, vf, if_a, max_a } => {
                Part::Led { name, anode: n(&anode)?, cathode: n(&cathode)?, vf: positive(vf, "vf")?, if_a: positive(if_a, "if_a")?, max_a: positive(max_a, "max_a")? }
            }
            Model::Button { a, b, on_ohms, pressed: down } => {
                pressed = down;
                Part::Button { name, a: n(&a)?, b: n(&b)?, on_ohms: positive(on_ohms, "on_ohms")? }
            }
        };
        Ok((part, pressed))
    }
}

fn run(m: Montage, hex: &str, root: &Path) -> Result<Value, String> {
    if m.schema_version != 1 || !m.device.eq_ignore_ascii_case("PIC16F887") {
        return Err("bench v1 solo admite schema_version 1 y PIC16F887".into());
    }
    if m.duration_ps == 0 || m.sample_period_ps == 0 || m.duration_ps > 1_000_000_000_000 || m.duration_ps.div_ceil(m.sample_period_ps) > 100_000 {
        return Err("se requiere una duración de hasta 1 s y hasta 100.000 muestras solicitadas".into());
    }
    let dev = pyxpic_validation::device::load_pic16f887(root)?;
    let firmware = Image::from_intel_hex(hex).map_err(|e| e.to_string())?;
    if firmware.is_empty() {
        return Err("firmware vacío".into());
    }
    if let Some((name, _)) = m.watch.iter().find(|(_, address)| **address >= 0x200) {
        return Err(format!("dirección de registro fuera del PIC16F887: {name}"));
    }
    let mut builder = CircuitBuilder::new(&dev.pack, &dev.sim, &dev.el, m.seed);
    let mut nets = BTreeMap::from([("GND".to_string(), GND)]);
    for name in &m.nets {
        if name.trim().is_empty() || nets.contains_key(name) {
            return Err(format!("red vacía o duplicada: {name:?}"));
        }
        nets.insert(name.clone(), builder.net(name));
    }
    let vdd = net(&nets, &m.power.vdd)?;
    if vdd == GND {
        return Err("VDD no puede referirse a GND".into());
    }
    builder.pic_power(vdd, nonnegative(m.power.idd_run_a, "idd_run_a")?, positive(m.power.off_ohms, "off_ohms")?).program(firmware.iter());
    let mut pin_names = BTreeSet::new();
    for (pin, connection) in &m.pins {
        if !pin_names.insert(pin.to_ascii_uppercase()) {
            return Err(format!("pin duplicado: {pin}"));
        }
        builder.pic_pin(pin, net(&nets, connection)?)?;
    }
    if let Some(i2c) = &m.i2c {
        let (sda, scl) = (net(&nets, &i2c.sda)?, net(&nets, &i2c.scl)?);
        if sda == scl || sda == GND || scl == GND || sda == vdd || scl == vdd {
            return Err("SDA y SCL requieren redes distintas de VDD y GND".into());
        }
        if m.pins.iter().find(|(p, _)| p.eq_ignore_ascii_case("RC4")).map(|(_, n)| n) != Some(&i2c.sda) || m.pins.iter().find(|(p, _)| p.eq_ignore_ascii_case("RC3")).map(|(_, n)| n) != Some(&i2c.scl)
        {
            return Err("para I²C, conecte RC4 a SDA y RC3 a SCL".into());
        }
        builder.i2c_bus(sda, scl);
    }
    let mut names = BTreeSet::new();
    let mut pressed = Vec::new();
    for component in m.parts {
        if component.name.trim().is_empty() || !names.insert(component.name.clone()) {
            return Err(format!("componente vacío o duplicado: {:?}", component.name));
        }
        let name = component.name.clone();
        let (part, down) = component.build(&nets).map_err(|e| format!("{name}: {e}"))?;
        builder.add(part);
        if down {
            pressed.push(name);
        }
    }
    let mut circuit = builder.build()?;
    for name in pressed {
        circuit.press(&name, true);
    }
    let mut samples = Vec::new();
    let mut previous = 0;
    let mut target = m.sample_period_ps.min(m.duration_ps);
    loop {
        circuit.run_until(target);
        let time_ps = circuit.sys.cpu.time.ps();
        if time_ps > previous {
            let voltages: BTreeMap<_, _> = m.nets.iter().map(|name| (name, circuit.net_volts(name))).collect();
            let registers: BTreeMap<_, _> = m.watch.iter().map(|(name, address)| (name, circuit.sys.bus.peek(*address))).collect();
            samples.push(json!({
                "time_ps": time_ps, "voltage_v": voltages, "cycles": circuit.sys.cpu.cycles, "pc": circuit.sys.cpu.pc,
                "reset": circuit.sys.in_reset(), "registers": registers,
            }));
            previous = time_ps;
        }
        if time_ps >= m.duration_ps {
            break;
        }
        target = ((time_ps / m.sample_period_ps + 1) * m.sample_period_ps).min(m.duration_ps);
    }
    let diagnostics: Vec<_> = circuit
        .diagnostics
        .iter()
        .map(|d| {
            json!({
                "time_ps": d.at.ps(), "kind": format!("{:?}", d.kind), "component": d.component, "net": d.net, "cause": d.cause,
            })
        })
        .collect();
    Ok(json!({
        "schema_version": 1,
        "device": "PIC16F887",
        "engine": "CircuitSim",
        "seed": m.seed,
        "hex_sha256": pyxpic_validation::hex::sha256_hex(hex.as_bytes()),
        "origin": "simulation",
        "physical_validation": "NOT_MEASURED",
        "sampling": { "requested_period_ps": m.sample_period_ps, "resolution": "instruction_end" },
        "samples": samples,
        "diagnostics": diagnostics,
    }))
}

fn execute(args: &[String]) -> Result<Value, String> {
    let (montage_path, hex, root) = match args {
        [cmd, montage, flag, hex] if cmd == "run" && flag == "--hex" => (montage, hex, Path::new(".")),
        [cmd, montage, flag, hex, root_flag, root] if cmd == "run" && flag == "--hex" && root_flag == "--root" => (montage, hex, Path::new(root)),
        _ => return Err("uso: pyxpic bench run montaje.json --hex firmware.hex [--root DIR]".into()),
    };
    let source = std::fs::read_to_string(montage_path).map_err(|e| format!("{montage_path}: {e}"))?;
    let montage = serde_json::from_str(&source).map_err(|e| format!("{montage_path}: {e}"))?;
    let firmware = std::fs::read_to_string(hex).map_err(|e| format!("{hex}: {e}"))?;
    run(montage, &firmware, root)
}

pub fn cli(args: &[String]) -> ExitCode {
    match execute(args) {
        Ok(report) => {
            println!("{}", serde_json::to_string_pretty(&report).expect("informe JSON válido"));
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("bench: {e}");
            ExitCode::FAILURE
        }
    }
}
