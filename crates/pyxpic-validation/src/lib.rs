//! Sistema de validación del simulador (plan `docs/plan-validacion-simulador.md`, V1–V3): qué se probó, contra qué referencia, en qué condiciones y con qué error.
//!
//! * [`Status`]: el resultado de una verificación (`PASS`, `FAIL`, `NOT_MEASURED`…). Una evaluación incompleta nunca es un `PASS`.
//! * [`measurement`]: el formato común de las capturas de banco (unidades, rol del dato, muestra, procedencia) y su validación estricta.
//! * [`c23`]: el recorrido integral de C23 (medición → curvas → circuito → firmware → comparación).
//! * [`report`]: el informe JSON y el legible, con el total de verificaciones de software por separado del número de experimentos físicos con evidencia independiente.

pub mod c23;
pub mod device;
pub mod external;
pub mod hex;
pub mod mdb;
pub mod measurement;
pub mod ngspice;
pub mod report;
pub mod trace;

use std::fmt;

/// El resultado de una verificación.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Pass,
    Fail,
    /// Falta medición física.
    NotMeasured,
    /// La incertidumbre o los datos no bastan para decidir.
    Inconclusive,
    /// El fenómeno o la referencia no están disponibles.
    Unsupported,
    /// Condición fuera de garantías.
    OutOfSpec,
    /// Una capacidad acreditada dejó de cumplir el criterio.
    Regression,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Pass => "PASS",
            Status::Fail => "FAIL",
            Status::NotMeasured => "NOT_MEASURED",
            Status::Inconclusive => "INCONCLUSIVE",
            Status::Unsupported => "UNSUPPORTED",
            Status::OutOfSpec => "OUT_OF_SPEC",
            Status::Regression => "REGRESSION",
        }
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// La decisión de la regla de medición: con error absoluto `e`, incertidumbre combinada `u` y tolerancia `t` en la misma unidad, aceptar si `e + u ≤ t`, fallar si `e − u > t`
/// y marcar inconcluso en la zona intermedia. Sin incertidumbre (`None`) no se declara precisión demostrada: inconcluso.
pub fn decide(abs_error: f64, uncertainty: Option<f64>, tolerance: f64) -> Status {
    let Some(u) = uncertainty else { return Status::Inconclusive };
    if !(abs_error.is_finite() && u.is_finite() && tolerance.is_finite()) || u < 0.0 {
        return Status::Fail;
    }
    if abs_error + u <= tolerance {
        Status::Pass
    } else if abs_error - u > tolerance {
        Status::Fail
    } else {
        Status::Inconclusive
    }
}
