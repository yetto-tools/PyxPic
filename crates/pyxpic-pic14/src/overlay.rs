//! Reparto de la RAM de locales y temporales (#26): dos valores comparten bytes si nunca estan vivos a la vez.
//!
//! No hay pila de datos ni recursion, asi que se puede saber al compilar:
//! - dentro de una funcion, con el analisis de vida de la IR (un destino no comparte con los operandos de su instruccion);
//! - entre funciones, lo que el que llama necesita **despues** de la llamada (y los argumentos mientras se copian) no comparte con nada de lo que
//!   usa la funcion llamada ni las que ella llama;
//! - lo del programa principal nunca comparte con lo de la interrupcion, que puede entrar en cualquier instante.
//!
//! Una local que se lee antes de escribirse conserva su byte para ella sola, como antes.

use std::collections::{BTreeSet, HashMap, HashSet};

use pyxpic_ir::ir::{Function, Inst, Module, Operand, Place, Terminator};
use pyxpic_ir::opt::{read_places, written};

/// Un local o temporal de una funcion.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Item {
    pub function: usize,
    pub place: Place,
}

pub struct Graph {
    pub items: Vec<Item>,
    /// Para cada item, los que no pueden compartir ningun byte con el.
    pub conflicts: Vec<BTreeSet<usize>>,
}

impl Graph {
    fn link(&mut self, a: usize, b: usize) {
        if a != b {
            self.conflicts[a].insert(b);
            self.conflicts[b].insert(a);
        }
    }
}

fn is_slot(p: Place) -> bool {
    matches!(p, Place::Local(_) | Place::Temp(_))
}

fn successors(t: &Terminator) -> Vec<usize> {
    match t {
        Terminator::Jump(a) => vec![*a],
        Terminator::Branch { then_bb, else_bb, .. } => vec![*then_bb, *else_bb],
        _ => Vec::new(),
    }
}

fn term_reads(t: &Terminator) -> Vec<Place> {
    match t {
        Terminator::Branch { cond: Operand::Place(p), .. } | Terminator::Return(Some(Operand::Place(p))) => vec![*p],
        _ => Vec::new(),
    }
}

/// Los valores vivos a la entrada de cada bloque.
fn live_in(f: &Function) -> Vec<HashSet<Place>> {
    let mut live: Vec<HashSet<Place>> = vec![HashSet::new(); f.blocks.len()];
    loop {
        let mut changed = false;
        for b in (0..f.blocks.len()).rev() {
            let block = &f.blocks[b];
            let mut set: HashSet<Place> = successors(&block.term).into_iter().flat_map(|s| live[s].iter().copied()).collect();
            set.extend(term_reads(&block.term).into_iter().filter(|p| is_slot(*p)));
            for inst in block.insts.iter().rev() {
                for d in written(inst) {
                    set.remove(&d);
                }
                set.extend(read_places(inst).into_iter().filter(|p| is_slot(*p)));
            }
            if set != live[b] {
                live[b] = set;
                changed = true;
            }
        }
        if !changed {
            return live;
        }
    }
}

fn reach(m: &Module, from: usize, out: &mut BTreeSet<usize>) {
    if out.insert(from) {
        for inst in m.functions[from].blocks.iter().flat_map(|b| &b.insts) {
            if let Inst::Call { func, .. } = inst {
                reach(m, *func, out);
            }
        }
    }
}

/// Los valores vivos justo antes de cada instruccion de cada bloque; la ultima entrada es la del salto o retorno final.
pub fn live_before(f: &Function) -> Vec<Vec<HashSet<Place>>> {
    let entry = live_in(f);
    f.blocks
        .iter()
        .map(|block| {
            let mut alive: HashSet<Place> = successors(&block.term).into_iter().flat_map(|s| entry[s].iter().copied()).collect();
            alive.extend(term_reads(&block.term).into_iter().filter(|p| is_slot(*p)));
            let mut out = vec![alive.clone()];
            for inst in block.insts.iter().rev() {
                for d in written(inst) {
                    alive.remove(&d);
                }
                alive.extend(read_places(inst).into_iter().filter(|p| is_slot(*p)));
                out.push(alive.clone());
            }
            out.reverse();
            out
        })
        .collect()
}

/// El grafo de interferencia de los locales y temporales de las funciones `live` (las que estan en ensamblador no participan).
pub fn graph(m: &Module, live: &[usize], isr: &HashSet<usize>) -> Graph {
    let mut items = Vec::new();
    let mut index: HashMap<Item, usize> = HashMap::new();
    let mut of_function: HashMap<usize, Vec<usize>> = HashMap::new();
    for &fi in live {
        let f = &m.functions[fi];
        if f.asm.is_some() {
            continue;
        }
        let places = (0..f.locals.len()).map(|i| Place::Local(i as u32)).chain((0..f.temps.len()).map(|i| Place::Temp(i as u32)));
        for place in places {
            let item = Item { function: fi, place };
            index.insert(item, items.len());
            of_function.entry(fi).or_default().push(items.len());
            items.push(item);
        }
    }
    let mut g = Graph { conflicts: vec![BTreeSet::new(); items.len()], items };

    for &fi in live {
        let f = &m.functions[fi];
        if f.asm.is_some() {
            continue;
        }
        let at = |p: Place| index[&Item { function: fi, place: p }];
        let entry = live_in(f);
        for block in &f.blocks {
            let mut alive: HashSet<Place> = successors(&block.term).into_iter().flat_map(|s| entry[s].iter().copied()).collect();
            alive.extend(term_reads(&block.term).into_iter().filter(|p| is_slot(*p)));
            for inst in block.insts.iter().rev() {
                let writes: Vec<Place> = written(inst).into_iter().filter(|p| is_slot(*p)).collect();
                let reads: Vec<Place> = read_places(inst).into_iter().filter(|p| is_slot(*p)).collect();
                // el generador puede escribir el destino antes de terminar de leer los operandos
                for &d in &writes {
                    for &other in alive.iter().chain(&reads).chain(&writes) {
                        g.link(at(d), at(other));
                    }
                }
                if let Inst::Call { func, .. } = inst {
                    let mut callees = BTreeSet::new();
                    reach(m, *func, &mut callees);
                    // lo que sigue vivo tras la llamada y los argumentos que se estan copiando a los parametros
                    let across: Vec<Place> = alive.iter().filter(|p| !writes.contains(p)).chain(&reads).copied().collect();
                    for p in across {
                        for callee in &callees {
                            for &other in of_function.get(callee).into_iter().flatten() {
                                g.link(at(p), other);
                            }
                        }
                    }
                }
                for d in &writes {
                    alive.remove(d);
                }
                alive.extend(reads);
            }
        }
        // los parametros ya tienen valor al entrar
        let params: Vec<Place> = (0..f.num_params).map(|i| Place::Local(i as u32)).collect();
        for &p in &params {
            for &other in params.iter().chain(entry[0].iter()) {
                g.link(at(p), at(other));
            }
        }
        // una local leida antes de escribirse (o un temporal, que no deberia): se queda con su byte; y una cuya direccion se toma, tambien
        let escaped = pyxpic_ir::opt::escaped(f);
        let early: Vec<Place> = entry[0].iter().copied().filter(|p| !params.contains(p)).chain(escaped).collect();
        for p in early {
            let a = at(p);
            for b in 0..g.items.len() {
                g.link(a, b);
            }
        }
    }

    for a in 0..g.items.len() {
        for b in a + 1..g.items.len() {
            if isr.contains(&g.items[a].function) != isr.contains(&g.items[b].function) {
                g.link(a, b);
            }
        }
    }
    g
}
