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

/// MiB em GiB quando passa de 1 GiB.
pub fn mib(v: &f64) -> String {
    if *v >= 1024.0 { format!("{} GiB", number(v / 1024.0, 2)) } else { format!("{} MiB", number(*v, 0)) }
}

/// [`mib`] para as capacidades, que são inteiras.
pub fn whole_mib(v: &u64) -> String {
    mib(&(*v as f64))
}
