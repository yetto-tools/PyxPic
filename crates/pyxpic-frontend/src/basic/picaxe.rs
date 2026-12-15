//! Dialecto PICAXE (`#picaxe 40X2`): los `bitN`. En PICAXE `bit0`..`bit31` son los bits de `b0`..`b3`. Los bytes y las palabras (`b0`..`b55` y `w0`..`w27`,
//! con `w0 = b1:b0`) comparten RAM en el IR (`Module::overlays`, ver `lower.rs`); un bit no es una variable direccionable, asi que este paso lo reescribe
//! antes de traducir el programa:
//!  * leer `bitN`    -> `(bK >> j) & 1`
//!  * `bitN = e`     -> `IF e <> 0 THEN bK = bK | mascara ELSE bK = bK & ~mascara`
//! Los `SYMBOL` que nombran un `bitN` se resuelven aqui y desaparecen.

use std::collections::HashMap;

use super::parse::{BArg, BCmp, BExpr, BExprKind, BOp, BStmt, BStmtKind, CaseItem};
use crate::diag::{Diagnostics, Span};

/// Un bit de `b0`..`b3`: `bit0`..`bit31`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Bit(u32);

fn virt_of(name: &str) -> Option<Bit> {
    let n = name.to_ascii_lowercase().strip_prefix("bit")?.parse::<u32>().ok()?;
    (n <= 31).then_some(Bit(n))
}

struct Rw<'a> {
    d: &'a mut Diagnostics,
    aliases: HashMap<String, Bit>,
}

fn name(span: Span, n: &str) -> BExpr {
    BExpr { span, kind: BExprKind::Name(n.to_string()) }
}
fn int(span: Span, v: i128) -> BExpr {
    BExpr { span, kind: BExprKind::Int(v) }
}
fn bin(op: BOp, l: BExpr, r: BExpr) -> BExpr {
    BExpr { span: l.span.to(r.span), kind: BExprKind::Bin(op, Box::new(l), Box::new(r)) }
}

impl Rw<'_> {
    fn virt(&self, n: &str) -> Option<Bit> {
        self.aliases.get(&n.to_ascii_lowercase()).copied().or_else(|| virt_of(n))
    }

    fn read(&self, v: Bit, sp: Span) -> BExpr {
        let n = v.0;
        bin(BOp::And, bin(BOp::Shr, name(sp, &format!("b{}", n / 8)), int(sp, (n % 8) as i128)), int(sp, 1))
    }

    fn expr(&mut self, e: &mut BExpr) {
        match &mut e.kind {
            BExprKind::Name(n) => {
                if let Some(v) = self.virt(n) {
                    *e = self.read(v, e.span);
                }
            }
            BExprKind::Dec(x) | BExprKind::Neg(x) | BExprKind::Not(x) => self.expr(x),
            BExprKind::Bin(_, l, r) | BExprKind::Cmp(_, l, r) => {
                self.expr(l);
                self.expr(r);
            }
            BExprKind::Call { args, .. } => self.args(args),
            _ => {}
        }
    }

    fn args(&mut self, args: &mut [BArg]) {
        for a in args {
            self.expr(&mut a.value);
        }
    }

    fn stmts(&mut self, list: Vec<BStmt>) -> Vec<BStmt> {
        let mut out = Vec::with_capacity(list.len());
        for s in list {
            self.stmt(s, &mut out);
        }
        out
    }

    fn stmt(&mut self, mut s: BStmt, out: &mut Vec<BStmt>) {
        let sp = s.span;
        match &mut s.kind {
            BStmtKind::Symbol { name: n, value } => {
                // `SYMBOL x = w1` y `SYMBOL flag = bit3` (o un alias de ellos): se resuelven aqui
                if let BExprKind::Name(t) = &value.kind {
                    if let Some(v) = self.virt(t) {
                        self.aliases.insert(n.to_ascii_lowercase(), v);
                        return;
                    }
                }
                self.expr(value);
            }
            BStmtKind::Dim { init: Some(e), .. } => self.expr(e),
            BStmtKind::Baud(e) => self.expr(e),
            BStmtKind::Assign { target, target_span, index, value } => {
                if let Some(i) = index {
                    self.expr(i);
                }
                self.expr(value);
                let Some(v) = self.virt(target).filter(|_| index.is_none()) else {
                    out.push(s);
                    return;
                };
                let (tsp, value) = (*target_span, value.clone());
                let assign = |t: String, v: BExpr| BStmt { span: sp, kind: BStmtKind::Assign { target: t, target_span: tsp, index: None, value: v } };
                let n = v.0;
                let (byte, mask) = (format!("b{}", n / 8), 1i128 << (n % 8));
                let set = assign(byte.clone(), bin(BOp::Or, name(tsp, &byte), int(tsp, mask)));
                let clear = assign(byte.clone(), bin(BOp::And, name(tsp, &byte), int(tsp, 255 ^ mask)));
                match value.kind {
                    BExprKind::Int(0) => out.push(clear),
                    BExprKind::Int(_) => out.push(set),
                    _ => {
                        let cond = BExpr { span: value.span, kind: BExprKind::Cmp(BCmp::Ne, Box::new(value), Box::new(int(tsp, 0))) };
                        out.push(BStmt { span: sp, kind: BStmtKind::If { arms: vec![(cond, vec![set])], orelse: vec![clear] } });
                    }
                }
                return;
            }
            BStmtKind::If { arms, orelse } => {
                for (c, body) in arms.iter_mut() {
                    self.expr(c);
                    *body = self.stmts(std::mem::take(body));
                }
                *orelse = self.stmts(std::mem::take(orelse));
            }
            BStmtKind::For { var, var_span, from, to, step, body } => {
                if self.virt(var).is_some() {
                    self.d.error("PYB0103", *var_span, format!("FOR {var} = ...: un contador bitN todavia no esta soportado en el dialecto PICAXE (usa un bN)"));
                }
                self.expr(from);
                self.expr(to);
                if let Some(e) = step {
                    self.expr(e);
                }
                *body = self.stmts(std::mem::take(body));
            }
            BStmtKind::Do { pre, post, body } => {
                for (_, c) in pre.iter_mut().chain(post.iter_mut()) {
                    self.expr(c);
                }
                *body = self.stmts(std::mem::take(body));
            }
            BStmtKind::While { cond, body } => {
                self.expr(cond);
                *body = self.stmts(std::mem::take(body));
            }
            BStmtKind::Select { subject, cases, default } => {
                self.expr(subject);
                for (items, body) in cases.iter_mut() {
                    for it in items.iter_mut() {
                        match it {
                            CaseItem::Value(v) => self.expr(v),
                            CaseItem::Range(a, b) => {
                                self.expr(a);
                                self.expr(b);
                            }
                        }
                    }
                    *body = self.stmts(std::mem::take(body));
                }
                *default = self.stmts(std::mem::take(default));
            }
            BStmtKind::Cmd { args, .. } => self.args(args),
            _ => {}
        }
        out.push(s);
    }
}

/// Reescribe los `bitN` del programa PICAXE como operaciones sobre `b0`..`b3`.
pub fn rewrite(stmts: Vec<BStmt>, d: &mut Diagnostics) -> Vec<BStmt> {
    Rw { d, aliases: HashMap::new() }.stmts(stmts)
}
