//! Acha as EEPROMs SPD que o kernel publica. A decodificação fica no core.

use bira_core::{
    CollectError,
    spd::{SpdReport, decode},
    t,
};

use crate::{
    SysRoot,
    sysfs::{file_name, list, read},
};

pub fn read_all(root: &SysRoot) -> SpdReport {
    let mut report = SpdReport::default();
    for dev in list(&root.path("/sys/bus/i2c/devices")) {
        let Ok(name) = read(&dev.join("name")) else { continue };
        if !matches!(name.as_str(), "ee1004" | "spd5118" | "spd") {
            continue;
        }
        let address = file_name(&dev);
        // O spd5118 publica a EEPROM pelo subsistema nvmem.
        let nvmem =
            list(&dev).into_iter().filter(|p| file_name(p).starts_with("spd5118")).map(|p| p.join("nvmem"));
        let path = std::iter::once(dev.join("eeprom")).chain(nvmem).find(|p| p.exists());
        let result = path
            .ok_or_else(|| {
                CollectError::Unsupported(t!(
                    "o driver {0} está no dispositivo, mas não publicou a EEPROM",
                    name
                ))
            })
            .and_then(|p| std::fs::read(&p).map_err(|e| CollectError::io(&p, &e)))
            .and_then(|bytes| decode(&address, &bytes));
        match result {
            Ok(module) => report.modules.push(module),
            Err(e) => report.notes.push(t!("{0}: {1}", address, e)),
        }
    }
    if report.modules.is_empty() && report.notes.is_empty() {
        report.notes.push(
            t!("Nenhuma EEPROM SPD publicada pelo kernel. Carregue o driver do tipo de memória (sudo modprobe ee1004 para DDR4, spd5118 para DDR5, at24 para DDR3) e o do SMBus (i2c_i801 ou i2c_piix4). Memória soldada costuma não ter SPD acessível."),
        );
    }
    report
}
