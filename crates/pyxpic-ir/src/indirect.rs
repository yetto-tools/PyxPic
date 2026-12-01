//! Punteros a funcion (docs/plan-c.md): un puntero es un numero de 8 bits (`FuncAddr`) y una llamada por puntero (`CallIndirect`) se resuelve
//! aqui, sobre el programa completo, en una cadena de comparaciones y llamadas directas a las funciones con esa firma. Asi el backend no
//! cambia, el grafo de llamadas (RAM por solapamiento, recursion, pila) ve todas las llamadas posibles y no hace falta una tabla de saltos.

use std::collections::{BTreeMap, BTreeSet};

use crate::ir::{AddrTarget, Block, Function, Inst, Module, Operand, Place, Terminator, Type};

const U8: Type = Type::Int { bits: 8, signed: false };

fn signature(f: &Function) -> (Vec<Type>, Type) {
    (f.locals.iter().take(f.num_params).map(|l| l.ty).collect(), f.ret)
}

/// Reemplaza `FuncAddr`, `CallIndirect` e `init_funcs` por constantes y llamadas directas. No hace nada si el programa no usa punteros a funcion.
pub fn resolve(m: &mut Module) -> Result<(), String> {
    let mut taken: BTreeSet<usize> = m.init_funcs.iter().map(|r| r.func).collect();
    let mut has_call = false;
    for f in &m.functions {
        for i in f.blocks.iter().flat_map(|b| &b.insts) {
            match i {
                Inst::FuncAddr { func, .. } => {
                    taken.insert(*func);
                }
                Inst::CallIndirect { .. } => has_call = true,
                _ => {}
            }
        }
    }
    if taken.is_empty() && !has_call {
        return Ok(());
    }
    if taken.len() > 255 {
        return Err(format!("se toma la direccion de {} funciones y un puntero a funcion distingue 255", taken.len()));
    }
    for &t in &taken {
        let f = &m.functions[t];
        if f.is_interrupt {
            return Err(format!("no se puede tomar la direccion de la interrupcion '{}'", f.name));
        }
        if f.blocks.is_empty() && f.asm.is_none() {
            return Err(format!("la funcion '{}' no esta definida", f.name));
        }
    }
    let ids: BTreeMap<usize, i128> = taken.iter().enumerate().map(|(k, f)| (*f, k as i128 + 1)).collect();

    // los valores iniciales
    for r in std::mem::take(&mut m.init_funcs) {
        let id = ids[&r.func];
        match r.target {
            AddrTarget::Global(g) => m.globals[g as usize].init = id,
            AddrTarget::Array(a) => {
                let len = m.arrays[a].1;
                if m.array_inits.len() <= a {
                    m.array_inits.resize(a + 1, Vec::new());
                }
                let bytes = &mut m.array_inits[a];
                if bytes.is_empty() {
                    bytes.resize(len, 0);
                }
                bytes[r.offset] = id as u8;
            }
            AddrTarget::Local(_) => {}
        }
    }

    let sigs: BTreeMap<usize, (Vec<Type>, Type)> = taken.iter().map(|&f| (f, signature(&m.functions[f]))).collect();
    for f in &mut m.functions {
        let mut b = 0;
        while b < f.blocks.len() {
            let mut i = 0;
            while i < f.blocks[b].insts.len() {
                match f.blocks[b].insts[i].clone() {
                    Inst::FuncAddr { dst, func } => {
                        f.blocks[b].insts[i] = Inst::Copy { dst, src: Operand::Const { value: ids[&func], ty: U8 } };
                    }
                    Inst::CallIndirect { dst, ptr, args, ret, params } => {
                        // lo que sigue a la llamada pasa a un bloque nuevo; este termina en la cadena de comparaciones
                        let tail = f.blocks[b].insts.split_off(i + 1);
                        f.blocks[b].insts.pop();
                        let term = std::mem::replace(&mut f.blocks[b].term, Terminator::Unreachable);
                        let cont = f.blocks.len();
                        f.blocks.push(Block { insts: tail, term });
                        let candidates: Vec<usize> = taken.iter().copied().filter(|c| sigs[c] == (params.clone(), ret)).collect();
                        let mut next = {
                            let default = f.blocks.len();
                            let mut insts = Vec::new();
                            if let Some(d) = dst {
                                insts.push(Inst::Copy { dst: d, src: Operand::Const { value: 0, ty: ret } });
                            }
                            f.blocks.push(Block { insts, term: Terminator::Jump(cont) });
                            default
                        };
                        for &c in candidates.iter().rev() {
                            let call = f.blocks.len();
                            f.blocks.push(Block { insts: vec![Inst::Call { dst, func: c, args: args.clone() }], term: Terminator::Jump(cont) });
                            f.temps.push(Type::Bool);
                            let cmp = Place::Temp((f.temps.len() - 1) as u32);
                            let test = f.blocks.len();
                            f.blocks.push(Block {
                                insts: vec![Inst::Compare { dst: cmp, op: crate::ir::CmpOp::Eq, lhs: ptr, rhs: Operand::Const { value: ids[&c], ty: U8 } }],
                                term: Terminator::Branch { cond: Operand::Place(cmp), then_bb: call, else_bb: next },
                            });
                            next = test;
                        }
                        f.blocks[b].term = Terminator::Jump(next);
                        break; // el resto de este bloque ya esta en `cont`
                    }
                    _ => {}
                }
                i += 1;
            }
            b += 1;
        }
    }
    Ok(())
}
