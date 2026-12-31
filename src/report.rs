//! Event reporting (log / progress / engine status) + simple file logging.
//!
//! Core logic never prints directly: it emits [`Event`]s through a [`Reporter`].
//! The CLI turns them into stderr lines, the GUI turns them into UI state.

use std::fmt;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EngineStatus {
    Stopped,
    Booting { serial: String },
    Running { serial: String },
}

impl fmt::Display for EngineStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EngineStatus::Stopped => write!(f, "stopped"),
            EngineStatus::Booting { serial } => write!(f, "booting ({serial})"),
            EngineStatus::Running { serial } => write!(f, "running ({serial})"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Progress {
    pub label: String,
    pub done: u64,
    /// 0 berarti indeterminate.
    pub total: u64,
}

#[derive(Clone, Debug)]
pub enum Event {
    Log(String),
    Progress(Option<Progress>),
    Engine(EngineStatus),
}

#[derive(Clone)]
pub struct Reporter {
    sink: Arc<dyn Fn(Event) + Send + Sync>,
}

impl Reporter {
    pub fn new(f: impl Fn(Event) + Send + Sync + 'static) -> Self {
        Self { sink: Arc::new(f) }
    }

    #[cfg(test)]
    pub fn noop() -> Self {
        Self::new(|_| {})
    }

    pub fn emit(&self, ev: Event) {
        (self.sink)(ev);
    }

    pub fn log(&self, msg: impl Into<String>) {
        let msg = msg.into();
        logging::write(&msg);
        self.emit(Event::Log(msg));
    }

    pub fn progress(&self, label: impl Into<String>, done: u64, total: u64) {
        self.emit(Event::Progress(Some(Progress {
            label: label.into(),
            done,
            total,
        })));
    }

    pub fn clear_progress(&self) {
        self.emit(Event::Progress(None));
    }

    pub fn engine(&self, status: EngineStatus) {
        self.emit(Event::Engine(status));
    }
}

/// Log file sederhana (append). Dipanggil dari mana saja setelah `init`.
pub mod logging {
    use std::fs::OpenOptions;
    use std::io::Write;
    use std::path::PathBuf;
    use std::sync::{Mutex, OnceLock};
    use std::time::{SystemTime, UNIX_EPOCH};

    static LOG_PATH: OnceLock<Mutex<PathBuf>> = OnceLock::new();
    const MAX_LOG_BYTES: u64 = 4 * 1024 * 1024;

    pub fn init(path: PathBuf) {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        // Rotasi sederhana: kalau log > 4 MB, ganti dengan file baru.
        if let Ok(meta) = std::fs::metadata(&path) {
            if meta.len() > MAX_LOG_BYTES {
                let _ = std::fs::remove_file(&path);
            }
        }
        let _ = LOG_PATH.set(Mutex::new(path));
    }

    pub fn write(line: &str) {
        let Some(path) = LOG_PATH.get() else { return };
        let Ok(path) = path.lock() else { return };
        let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&*path) else {
            return;
        };
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = writeln!(file, "[{ts}] {line}");
    }
}
