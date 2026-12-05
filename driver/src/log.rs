use std::io::Write;

/// Agrega una línea a %APPDATA%\SimpleMatrix\log.txt. Nunca se llama desde el hilo de audio.
pub fn log(msg: &str) {
    let Some(dir) = common::config::dir() else { return };
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("log.txt");
    // Evitar que crezca sin límite.
    if std::fs::metadata(&path).map(|m| m.len() > 512 * 1024).unwrap_or(false) {
        let _ = std::fs::remove_file(&path);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = writeln!(f, "[{t}] {msg}");
    }
}
