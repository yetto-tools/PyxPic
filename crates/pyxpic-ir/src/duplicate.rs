//! Duplicacion de funciones compartidas (como XC8, guia §5.8 "Function Duplication"): una funcion que llama `main` y tambien la interrupcion
//! no puede ser reentrante en estos PIC (sus variables viven en posiciones fijas), asi que la interrupcion usa su propia copia. Las copias se
//! numeran al final de la tabla de funciones; todo lo que se alcanza desde la interrupcion llama a las copias.

use std::collections::BTreeSet;

use crate::ir::{Function, Inst, Module};

fn reach(m: &Module, root: usize) -> BTreeSet<usize> {
    let mut seen = BTreeSet::new();
    let mut work = vec![root];
    while let Some(f) = work.pop() {
        if !seen.insert(f) {
            continue;
        }
        for inst in m.functions[f].blocks.iter().flat_map(|b| &b.insts) {
            if let Inst::Call { func, .. } = inst {
                work.push(*func);
            }
        }
    }
    seen
}

/// Duplica las funciones alcanzables a la vez desde `main` y desde la interrupcion. No hace nada sin interrupcion o sin `main`.
pub fn duplicate_shared(m: &mut Module) {
    let Some(main) = m.functions.iter().position(|f| f.name == "main") else { return };
    let isrs: Vec<usize> = (0..m.functions.len()).filter(|&i| m.functions[i].is_interrupt).collect();
    if isrs.is_empty() {
        return;
    }
    let from_main = reach(m, main);
    let from_isr: BTreeSet<usize> = isrs.iter().flat_map(|&i| reach(m, i)).collect();
    // las funciones en ensamblador (los intrinsecos CLRWDT, SLEEP...) no usan variables propias: se comparten
    let shared: Vec<usize> = from_main.intersection(&from_isr).copied().filter(|&f| m.functions[f].asm.is_none() && !m.functions[f].is_interrupt).collect();
    if shared.is_empty() {
        return;
    }
    let base = m.functions.len();
    let copy_of = |f: usize| shared.iter().position(|&s| s == f).map(|k| base + k);
    for &f in &shared {
        let mut c: Function = m.functions[f].clone();
        c.name = format!("{}__isr", c.name);
        m.functions.push(c);
    }
    // quien corre dentro de la interrupcion llama a las copias: la propia interrupcion, sus funciones exclusivas y las copias
    let in_isr: Vec<usize> = from_isr.iter().map(|&f| copy_of(f).unwrap_or(f)).collect();
    for f in in_isr {
        for inst in m.functions[f].blocks.iter_mut().flat_map(|b| &mut b.insts) {
            if let Inst::Call { func, .. } = inst {
                if let Some(c) = copy_of(*func) {
                    *func = c;
                }
            }
        }
    }
}
