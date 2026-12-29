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

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &std::path::Path, path: &str, content: &[u8]) {
        let path = root.join("sys/bus/i2c/devices").join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }

    #[test]
    fn explains_every_module_it_cannot_read() {
        let tmp = tempfile::tempdir().unwrap();
        let root = SysRoot::isolated(tmp.path());
        assert!(read_all(&root).notes[0].to_string().contains("modprobe"));

        write(tmp.path(), "0-0050/name", b"ee1004");
        // O spd5118 entrega a EEPROM por nvmem, aqui com um conteúdo curto demais.
        write(tmp.path(), "0-0051/name", b"spd5118");
        write(tmp.path(), "0-0051/spd5118-0/nvmem", &[0, 0, 0x12]);
        write(tmp.path(), "0-0052/name", b"outro");
        let report = read_all(&root);
        assert!(report.modules.is_empty());
        let notes: Vec<String> = report.notes.iter().map(ToString::to_string).collect();
        assert_eq!(notes.len(), 2);
        assert!(notes[0].contains("não publicou a EEPROM"), "{notes:?}");
        assert!(notes[1].contains("0-0051") && notes[1].contains("bytes"), "{notes:?}");
    }
}
