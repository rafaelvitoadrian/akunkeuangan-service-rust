//! Native terminal + optional append-only file logging.
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};
use std::{fs::File, io::{self, Write}, sync::{Arc, Mutex}};

#[derive(Clone)]
struct LogWriter(Option<Arc<Mutex<File>>>);

impl Write for LogWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        io::stdout().lock().write_all(bytes)?;
        if let Some(file) = &self.0 {
            file.lock().map_err(|_| io::Error::other("log file lock poisoned"))?.write_all(bytes)?;
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        io::stdout().lock().flush()?;
        if let Some(file) = &self.0 {
            file.lock().map_err(|_| io::Error::other("log file lock poisoned"))?.flush()?;
        }
        Ok(())
    }
}

/// New log files are readable by the service user only. Existing files keep their mode.
fn open_log(path: &std::path::Path) -> io::Result<File> {
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

pub fn init() -> anyhow::Result<()> {
    let log_path = std::env::var("APP_LOG_FILE").ok().filter(|p| !p.is_empty());
    let file = if let Some(path) = &log_path {
        let path = std::path::Path::new(path);
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        Some(Arc::new(Mutex::new(open_log(path)?)))
    } else { None };
    let writer = LogWriter(file);
    // Grafana is optional: a problem there is reported here and changes nothing else.
    let export = super::telemetry::start();
    let (layer, problem) = match export {
        Ok(layer) => (layer, None),
        Err(problem) => (None, Some(problem)),
    };
    tracing_subscriber::registry()
        .with(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .with(tracing_subscriber::fmt::layer().with_ansi(false).with_writer(move || writer.clone()))
        .with(layer)
        .init();
    if let Some(problem) = problem {
        tracing::warn!(problem, "Grafana export is off; the service runs without it");
    }
    if let Some(path) = log_path { tracing::info!(path, "file logging enabled"); }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn new_log_files_are_private_and_append_only() {
        let path = std::env::temp_dir().join(format!("akun-log-{}", uuid::Uuid::new_v4()));
        for line in ["a", "b"] {
            std::io::Write::write_all(&mut super::open_log(&path).unwrap(), line.as_bytes()).unwrap();
        }
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!((mode, text.as_str()), (0o600, "ab"));
    }
}
