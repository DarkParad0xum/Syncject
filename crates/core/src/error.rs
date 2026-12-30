use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

/// Fehler des Kerns: ein i18n-Schluessel plus Argumente, nie fertiger Text.
/// Serialisiert als `{ key, args }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoreError {
    pub key: String,
    pub args: BTreeMap<String, String>,
}

impl CoreError {
    pub fn new(key: impl Into<String>) -> Self {
        CoreError {
            key: key.into(),
            args: BTreeMap::new(),
        }
    }

    pub fn arg(mut self, name: impl Into<String>, value: impl ToString) -> Self {
        self.args.insert(name.into(), value.to_string());
        self
    }
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.key)?;
        for (k, v) in &self.args {
            write!(f, " {k}={v}")?;
        }
        Ok(())
    }
}

impl std::error::Error for CoreError {}

pub type Result<T> = std::result::Result<T, CoreError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_as_key_and_args() {
        let e = CoreError::new("remote.in_use").arg("jobs", "A, B");
        assert_eq!(
            serde_json::to_value(&e).unwrap(),
            serde_json::json!({"key": "remote.in_use", "args": {"jobs": "A, B"}})
        );
    }
}
