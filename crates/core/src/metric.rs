use serde::Serialize;

use crate::Result;

/// Um valor lido do hardware, ou `None` com o motivo.
///
/// Quando há valor, `note` pode trazer a origem ou uma ressalva sobre ele.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Metric<T> {
    pub value: Option<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl<T> Metric<T> {
    pub fn ok(value: T) -> Self {
        Self { value: Some(value), note: None }
    }

    pub fn noted(value: T, note: impl Into<String>) -> Self {
        Self { value: Some(value), note: Some(note.into()) }
    }

    pub fn na(reason: impl Into<String>) -> Self {
        Self { value: None, note: Some(reason.into()) }
    }

    pub fn from_option(value: Option<T>, reason: impl Into<String>) -> Self {
        match value {
            Some(v) => Self::ok(v),
            None => Self::na(reason),
        }
    }

    pub fn is_available(&self) -> bool {
        self.value.is_some()
    }

    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Metric<U> {
        Metric { value: self.value.map(f), note: self.note }
    }

    /// Usa `other` apenas se este valor não estiver disponível.
    pub fn or(self, other: impl FnOnce() -> Self) -> Self {
        if self.is_available() { self } else { other() }
    }
}

impl<T> Default for Metric<T> {
    fn default() -> Self {
        Self::na("este driver não expõe a métrica")
    }
}

impl<T> From<Result<T>> for Metric<T> {
    fn from(result: Result<T>) -> Self {
        match result {
            Ok(v) => Self::ok(v),
            Err(e) => Self::na(e.to_string()),
        }
    }
}
