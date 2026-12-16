//! Objetos relocalizables y enlazador (docs/enlazador.md).
//!
//! Un `Object` es lo que produce compilar **un** archivo (`pyxpic build -c x.c`): su IR, los simbolos que define y exporta, los que usa y
//! define otro archivo (`imports`, cuyas entradas en la IR son marcadores que el enlace reemplaza) y los ajustes de configuracion que pidio.
//! `link` junta varios objetos en un unico `Module`: renumera funciones, variables, arreglos y tablas, resuelve cada simbolo importado con el
//! exportado del mismo nombre (comprobando que los tipos coinciden) y deja la IR lista para el backend, que reparte la RAM de todo el programa
//! a la vez (el reparto de RAM por grafo de llamadas, #26, necesita ver todo el programa).

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::ir::{AddrTarget, Function, Inst, Module, Operand, Place};
use crate::opt;

pub const FORMAT: &str = "pyxpic-object";
pub const VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SymKind {
    Function,
    /// Una variable escalar de la IR (`Module::globals`).
    Global,
    /// Un arreglo de bytes (`Module::arrays`): arreglos y structs.
    Array,
}

/// Un simbolo: su nombre en C, que es y su posicion en la tabla correspondiente del modulo del objeto.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Symbol {
    pub name: String,
    pub kind: SymKind,
    pub index: usize,
}

/// Lo que el frontend sabe de los simbolos de un archivo al terminar de bajarlo.
#[derive(Clone, Debug, Default)]
pub struct Info {
    pub exports: Vec<Symbol>,
    pub imports: Vec<Symbol>,
    pub texts: Option<usize>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Object {
    pub format: String,
    pub version: u32,
    /// El archivo fuente (para los mensajes).
    pub name: String,
    pub device: Option<String>,
    /// `#pragma config NOMBRE = VALOR`.
    pub config: Vec<(String, String)>,
    pub module: Module,
    pub exports: Vec<Symbol>,
    /// Marcadores: su `index` es una entrada de `module` que solo existe para que el codigo pueda referirse al simbolo.
    pub imports: Vec<Symbol>,
    /// La tabla `Rom` de textos (`const char *`), si el objeto la usa: valores de punteros que dependen de su posicion.
    pub texts: Option<usize>,
}

impl Object {
    pub fn check(&self) -> Result<(), String> {
        if self.format != FORMAT {
            return Err(format!("'{}' no es un objeto de PyxPic", self.name));
        }
        if self.version != VERSION {
            return Err(format!("'{}' es de la version {} del formato de objetos (esta es la {VERSION}): vuelve a compilarlo", self.name, self.version));
        }
        Ok(())
    }
}

/// Los indices nuevos de lo que aporta un objeto (`None`: un marcador de importacion, que no se copia).
struct Maps {
    funcs: Vec<Option<usize>>,
    globals: Vec<Option<usize>>,
    arrays: Vec<Option<usize>>,
    roms: Vec<usize>,
    file_base: u16,
}

fn is_import(o: &Object, kind: SymKind, index: usize) -> bool {
    o.imports.iter().any(|s| s.kind == kind && s.index == index)
}

fn remap(inst: &mut Inst, m: &Maps) {
    opt::for_each_place_mut(inst, |p| {
        if let Place::Global(g) = p {
            *g = m.globals[*g as usize].expect("referencia a un marcador sin resolver") as u32;
        }
    });
    match inst {
        Inst::Call { func, .. } => *func = m.funcs[*func].expect("llamada a un marcador sin resolver"),
        Inst::ArrGet { arr, .. } | Inst::ArrSet { arr, .. } => *arr = m.arrays[*arr].expect("arreglo sin resolver"),
        Inst::AddrOf { target, .. } => match target {
            AddrTarget::Global(g) => *g = m.globals[*g as usize].expect("variable sin resolver") as u32,
            AddrTarget::Array(a) => *a = m.arrays[*a].expect("arreglo sin resolver"),
            AddrTarget::Local(_) => {}
        },
        Inst::FuncAddr { func, .. } => *func = m.funcs[*func].expect("funcion sin resolver"),
        Inst::RomGet { rom, .. } => *rom = m.roms[*rom],
        Inst::Line { file, .. } => *file += m.file_base,
        _ => {}
    }
}

/// Une los objetos en un modulo. Los errores se devuelven todos juntos.
pub fn link(objects: &[Object]) -> Result<Module, Vec<String>> {
    let mut errors = Vec::new();
    for o in objects {
        if let Err(e) = o.check() {
            errors.push(e);
        }
        if !o.module.pins.is_empty() {
            errors.push(format!("{}: los pines de la API de Python no se pueden enlazar en C", o.name));
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    // el mismo PIC en todos
    let device = objects.iter().find_map(|o| o.device.clone());
    for o in objects {
        if o.device.is_some() && o.device != device {
            errors.push(format!("{} es para {} y los demas para {}", o.name, o.device.as_deref().unwrap_or("?"), device.as_deref().unwrap_or("?")));
        }
    }
    // la tabla de textos: solo un objeto puede aportar cadenas; los demas (la biblioteca) solo la leen por puntero y comparten la del dueño
    let owns = |o: &Object| o.texts.is_some_and(|t| !o.module.roms[t].1.is_empty());
    if objects.iter().filter(|o| owns(o)).count() > 1 {
        let who: Vec<&str> = objects.iter().filter(|o| owns(o)).map(|o| o.name.as_str()).collect();
        errors.push(format!("varios archivos usan cadenas o tablas por puntero ({}): de momento solo uno puede, porque esos punteros son posiciones en una unica tabla de textos", who.join(", ")));
    }

    // fase A: los indices nuevos
    let mut maps: Vec<Maps> = Vec::new();
    let mut shared: Option<usize> = None;
    let mut skip_rom: Vec<(usize, usize)> = Vec::new();
    let (mut nf, mut ng, mut na, mut nr, mut nfile) = (0, 0, 0, 0, 0u16);
    for o in objects {
        let m = &o.module;
        let next = |count: usize, kind: SymKind, n: &mut usize| -> Vec<Option<usize>> {
            (0..count)
                .map(|i| {
                    if is_import(o, kind, i) {
                        None
                    } else {
                        *n += 1;
                        Some(*n - 1)
                    }
                })
                .collect()
        };
        let funcs = next(m.functions.len(), SymKind::Function, &mut nf);
        let globals = next(m.globals.len(), SymKind::Global, &mut ng);
        let arrays = next(m.arrays.len(), SymKind::Array, &mut na);
        // la tabla de textos de un objeto sin cadenas propias se une a la de quien las tiene (o a la primera que haya)
        let any_owner = objects.iter().any(owns);
        let mine = !owns(o);
        let roms = (0..m.roms.len())
            .map(|i| {
                if o.texts == Some(i) && mine && (shared.is_some() || any_owner) {
                    skip_rom.push((maps.len(), i));
                    usize::MAX
                } else {
                    nr += 1;
                    if o.texts == Some(i) {
                        shared = Some(nr - 1);
                    }
                    nr - 1
                }
            })
            .collect();
        maps.push(Maps { funcs, globals, arrays, roms, file_base: nfile });
        nfile += m.files.len() as u16;
    }

    let placeholders: HashSet<(usize, usize)> = skip_rom.iter().copied().collect();
    for (k, i) in skip_rom {
        maps[k].roms[i] = shared.expect("hay una tabla de textos con dueño");
    }
    // los simbolos exportados, por nombre: (indice nuevo, objeto, indice original)
    let mut table: HashMap<String, (SymKind, usize, usize, usize)> = HashMap::new();
    for (k, o) in objects.iter().enumerate() {
        for s in &o.exports {
            let new = match s.kind {
                SymKind::Function => maps[k].funcs.get(s.index).copied().flatten(),
                SymKind::Global => maps[k].globals.get(s.index).copied().flatten(),
                SymKind::Array => maps[k].arrays.get(s.index).copied().flatten(),
            };
            let Some(new) = new else {
                errors.push(format!("{}: el simbolo exportado '{}' no existe", o.name, s.name));
                continue;
            };
            if let Some((_, _, other, _)) = table.insert(s.name.clone(), (s.kind, new, k, s.index)) {
                errors.push(format!("simbolo duplicado '{}': esta definido en {} y en {}", s.name, objects[other].name, o.name));
            }
        }
    }

    // fase B: cada importacion con su definicion
    let mut grow: HashMap<usize, usize> = HashMap::new();
    for (k, o) in objects.iter().enumerate() {
        for s in &o.imports {
            let Some(&(kind, new, def_obj, def_index)) = table.get(&s.name) else {
                errors.push(format!("{}: simbolo sin definir '{}'", o.name, s.name));
                continue;
            };
            if kind != s.kind {
                errors.push(format!("{}: '{}' se usa como {:?} y {} lo define como {:?}", o.name, s.name, s.kind, objects[def_obj].name, kind));
                continue;
            }
            match kind {
                SymKind::Function => {
                    let (want, have): (&Function, &Function) = (&o.module.functions[s.index], &objects[def_obj].module.functions[def_index]);
                    let sig = |f: &Function| (f.num_params, f.ret, f.locals.iter().take(f.num_params).map(|l| l.ty).collect::<Vec<_>>());
                    if sig(want) != sig(have) {
                        errors.push(format!("{}: '{}' se declara con otros parametros o tipo de retorno que en {}", o.name, s.name, objects[def_obj].name));
                        continue;
                    }
                    maps[k].funcs[s.index] = Some(new);
                }
                SymKind::Global => {
                    if o.module.globals[s.index].ty != objects[def_obj].module.globals[def_index].ty {
                        errors.push(format!("{}: '{}' se declara con otro tipo que en {}", o.name, s.name, objects[def_obj].name));
                        continue;
                    }
                    maps[k].globals[s.index] = Some(new);
                }
                SymKind::Array => {
                    let (want, have) = (o.module.arrays[s.index].1, objects[def_obj].module.arrays[def_index].1);
                    // el area de argumentos variables de una funcion (`__va_f`) mide lo que pasa la llamada que mas bytes lleva, de cualquier archivo
                    if s.name.starts_with("__va_") {
                        let len = grow.entry(new).or_insert(have);
                        *len = (*len).max(want);
                        maps[k].arrays[s.index] = Some(new);
                        continue;
                    }
                    if want > have && want != 255 {
                        errors.push(format!("{}: '{}' se declara de {want} bytes y en {} tiene {have}", o.name, s.name, objects[def_obj].name));
                        continue;
                    }
                    maps[k].arrays[s.index] = Some(new);
                }
            }
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    // fase C: el modulo unido
    let mut out = Module::default();
    let mut names: HashSet<String> = HashSet::new();
    let mut config: BTreeMap<String, (String, String)> = BTreeMap::new();
    for (k, o) in objects.iter().enumerate() {
        let (m, map) = (&o.module, &maps[k]);
        for (i, f) in m.functions.iter().enumerate() {
            if map.funcs[i].is_none() || is_import(o, SymKind::Function, i) {
                continue;
            }
            let mut f = f.clone();
            if !names.insert(f.name.clone()) {
                f.name = format!("{}@{}", f.name, k);
                names.insert(f.name.clone());
            }
            for b in &mut f.blocks {
                for inst in &mut b.insts {
                    remap(inst, map);
                }
                for op in opt::terminator_operands_mut(&mut b.term) {
                    if let Operand::Place(Place::Global(g)) = op {
                        *g = map.globals[*g as usize].expect("variable sin resolver") as u32;
                    }
                }
            }
            out.functions.push(f);
        }
        for (i, g) in m.globals.iter().enumerate() {
            if !is_import(o, SymKind::Global, i) {
                out.globals.push(g.clone());
            }
        }
        for (i, a) in m.arrays.iter().enumerate() {
            if !is_import(o, SymKind::Array, i) {
                out.arrays.push(a.clone());
                out.array_inits.push(m.array_inits.get(i).cloned().unwrap_or_default());
            }
        }
        for o in &m.overlays {
            let (global, base) = (map.globals[o.global as usize].expect("variable sin resolver") as u32, map.globals[o.base as usize].expect("variable sin resolver") as u32);
            out.overlays.push(crate::ir::Overlay { global, base, offset: o.offset });
        }
        for (t, a) in &m.absolute {
            let target = match *t {
                AddrTarget::Global(g) => AddrTarget::Global(map.globals[g as usize].expect("variable sin resolver") as u32),
                AddrTarget::Array(x) => AddrTarget::Array(map.arrays[x].expect("arreglo sin resolver")),
                AddrTarget::Local(l) => AddrTarget::Local(l),
            };
            out.absolute.push((target, *a));
        }
        out.eeprom.extend(m.eeprom.iter().cloned());
        for t in &m.persistent {
            let target = match *t {
                AddrTarget::Global(g) => AddrTarget::Global(map.globals[g as usize].expect("variable sin resolver") as u32),
                AddrTarget::Array(a) => AddrTarget::Array(map.arrays[a].expect("arreglo sin resolver")),
                AddrTarget::Local(l) => AddrTarget::Local(l),
            };
            out.persistent.push(target);
        }
        for r in &m.init_funcs {
            let target = match r.target {
                AddrTarget::Global(g) => AddrTarget::Global(map.globals[g as usize].expect("variable sin resolver") as u32),
                AddrTarget::Array(a) => AddrTarget::Array(map.arrays[a].expect("arreglo sin resolver")),
                AddrTarget::Local(l) => AddrTarget::Local(l),
            };
            out.init_funcs.push(crate::ir::InitFunc { target, offset: r.offset, func: map.funcs[r.func].expect("funcion sin resolver") });
        }
        for (i, r) in m.roms.iter().enumerate() {
            // las tablas de textos de quienes solo las leen no se copian: usan la compartida
            if !placeholders.contains(&(k, i)) {
                out.roms.push(r.clone());
            }
        }
        out.files.extend(m.files.iter().cloned());
        for (name, value) in &o.config {
            match config.get(name) {
                Some((old, from)) if old != value => errors.push(format!("#pragma config {name} se da con dos valores: {old} ({from}) y {value} ({})", o.name)),
                Some(_) => {}
                None => {
                    config.insert(name.clone(), (value.clone(), o.name.clone()));
                }
            }
        }
    }
    // las areas de argumentos variables crecen hasta la llamada que mas bytes lleva
    for (index, len) in &grow {
        if let Some(a) = out.arrays.get_mut(*index) {
            a.1 = a.1.max(*len);
        }
    }
    out.device = device;
    out.adc_acq_ns = objects.first().map_or(11_500, |o| o.module.adc_acq_ns);
    match objects.iter().find(|o| !o.module.clock_defaulted && o.module.clock_hz.is_some()) {
        Some(o) => {
            out.clock_hz = o.module.clock_hz;
            out.clock_defaulted = false;
        }
        None => {
            out.clock_hz = objects.first().and_then(|o| o.module.clock_hz);
            out.clock_defaulted = true;
        }
    }
    out.clock_source = objects.iter().find_map(|o| o.module.clock_source.clone());
    if errors.is_empty() {
        Ok(out)
    } else {
        Err(errors)
    }
}

/// Los ajustes `#pragma config` de todos los objetos, sin repetir.
pub fn merged_config(objects: &[Object]) -> Vec<(String, String)> {
    let mut seen = HashSet::new();
    objects.iter().flat_map(|o| o.config.iter()).filter(|(n, _)| seen.insert(n.clone())).cloned().collect()
}
