//! Valores com unidade, no separador decimal do idioma atual.

use crate::i18n::number;

pub fn mhz(v: &f64) -> String {
    format!("{} MHz", number(*v, 0))
}

pub fn watts(v: &f64) -> String {
    format!("{} W", number(*v, 1))
}

pub fn volts(v: &f64) -> String {
    format!("{} V", number(*v, 2))
}

pub fn celsius(v: &f64) -> String {
    format!("{} °C", number(*v, 1))
}

pub fn percent(v: &f64) -> String {
    format!("{} %", number(*v, 1))
}

pub fn rpm(v: &f64) -> String {
    format!("{} RPM", number(*v, 0))
}

pub fn multiplier(v: &f64) -> String {
    format!("x{}", number(*v, 1))
}

pub fn mts(v: &u32) -> String {
    format!("{v} MT/s")
}

pub fn gbs(v: &f64) -> String {
    format!("{} GB/s", number(*v, 1))
}

/// Clock real da DRAM, metade da taxa de transferência.
pub fn dram_mhz(mts: &u32) -> String {
    format!("{} MHz", mts / 2)
}

/// MiB em GiB quando passa de 1 GiB.
pub fn mib(v: &f64) -> String {
    if *v >= 1024.0 { format!("{} GiB", number(v / 1024.0, 2)) } else { format!("{} MiB", number(*v, 0)) }
}

/// [`mib`] para as capacidades, que são inteiras.
pub fn whole_mib(v: &u64) -> String {
    mib(&(*v as f64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units() {
        // O idioma padrão é o português, com vírgula.
        assert_eq!(mhz(&4100.4), "4100 MHz");
        assert_eq!((watts(&17.0), volts(&1.2)), ("17,0 W".into(), "1,20 V".into()));
        assert_eq!((celsius(&58.0), percent(&7.5)), ("58,0 °C".into(), "7,5 %".into()));
        assert_eq!(
            (rpm(&900.0), multiplier(&41.0), mts(&3200)),
            ("900 RPM".into(), "x41,0".into(), "3200 MT/s".into())
        );
        assert_eq!((gbs(&25.6), dram_mhz(&3200)), ("25,6 GB/s".into(), "1600 MHz".into()));
        assert_eq!((mib(&512.0), whole_mib(&8192)), ("512 MiB".into(), "8,00 GiB".into()));
    }
}
