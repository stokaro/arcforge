//! One JSON object per line, with the time since the provider started.

use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

use serde_json::Value;

pub struct Log {
    started: Instant,
    file: Option<Mutex<File>>,
}

impl Log {
    pub fn new(path: Option<&Path>) -> std::io::Result<Self> {
        Ok(Self {
            started: Instant::now(),
            file: path.map(File::create).transpose()?.map(Mutex::new),
        })
    }

    pub fn event(&self, kind: &str, mut fields: Value) {
        let t = (self.started.elapsed().as_secs_f64() * 10_000.0).round() / 10.0;
        if let Value::Object(map) = &mut fields {
            map.insert("t_ms".into(), t.into());
            map.insert("event".into(), kind.into());
        }
        let line = format!("{fields}\n");
        if let Some(file) = &self.file {
            let mut file = file.lock().unwrap_or_else(|poison| poison.into_inner());
            let _ = file.write_all(line.as_bytes());
            let _ = file.flush();
        }
        print!("{line}");
        let _ = std::io::stdout().flush();
    }
}
