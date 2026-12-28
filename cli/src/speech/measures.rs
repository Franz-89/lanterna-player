//! What the command line measures on this computer, in a file of its own: `settings.toml` is only
//! read, and what the app measured there comes first.

use std::path::{Path, PathBuf};

use lanterna_core::common::write_atomic;
use lanterna_core::speech::CpuCheck;
use serde_json::{Map, Value, json};

const FILE: &str = "command-line.json";

#[derive(Debug, Default, PartialEq)]
pub struct Measures {
    path: PathBuf,
    /// The speed of the accurate speech model, in times real time.
    pub turbo_rtf: Option<f64>,
    /// The processor check of the local translation.
    pub cpu_check: Option<CpuCheck>,
}

impl Measures {
    /// What the data folder holds; nothing when the file is missing or cannot be read.
    pub fn load(data: &Path) -> Measures {
        let path = data.join(FILE);
        let kept: Value = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Measures {
            path,
            turbo_rtf: kept["turbo_rtf"].as_f64(),
            cpu_check: serde_json::from_value(kept["cpu_check"].clone()).ok(),
        }
    }

    pub fn save(&self) -> lanterna_core::Result<()> {
        let mut kept = Map::new();
        if let Some(rtf) = self.turbo_rtf {
            kept.insert("turbo_rtf".into(), json!(rtf));
        }
        if let Some(check) = &self.cpu_check {
            kept.insert("cpu_check".into(), json!(check));
        }
        write_atomic(&self.path, Value::Object(kept).to_string().as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_saved_is_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let mut measures = Measures::load(&data);
        assert_eq!((measures.turbo_rtf, &measures.cpu_check), (None, &None));
        measures.turbo_rtf = Some(4.2);
        measures.cpu_check = Some(CpuCheck {
            cpu: "a".into(),
            model: "b".into(),
            secs: 3.0,
            limit: 30.0,
        });
        measures.save().unwrap();
        assert_eq!(Measures::load(&data), measures);
    }

    #[test]
    fn a_damaged_file_counts_as_nothing() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE), "{nonsense").unwrap();
        assert_eq!(Measures::load(dir.path()).turbo_rtf, None);
    }
}
