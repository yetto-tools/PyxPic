//! El dispositivo que usan la validación y el banco de montajes: el pack, los registros de simulación y la especificación eléctrica del PIC16F887.

use std::path::Path;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};

pub struct Device {
    pub pack: DevicePack,
    pub sim: SimRegisters,
    pub el: ElectricalSpec,
}

/// Carga `devices/pic16f887` desde la raíz del repositorio `root`.
pub fn load_pic16f887(root: &Path) -> Result<Device, String> {
    let dir = root.join("devices/pic16f887");
    Ok(Device {
        pack: DevicePack::load(&dir).map_err(|e| format!("{}: {e:?}", dir.display()))?,
        sim: SimRegisters::load(&dir).map_err(|e| format!("{e:?}"))?,
        el: ElectricalSpec::load(&dir).map_err(|e| format!("{e:?}"))?,
    })
}
