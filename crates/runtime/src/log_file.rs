//! The log both shells keep in the data folder, for the diagnostics bundle: a file per day, seven kept.

use std::path::Path;

use tracing_appender::rolling::{InitError, RollingFileAppender, Rotation};

/// Opens today's file, `darksoulseek.<date>.log`, and drops the ones past the seventh.
pub fn open(data_dir: &Path) -> Result<RollingFileAppender, InitError> {
    RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .max_log_files(7)
        .filename_prefix("darksoulseek")
        .filename_suffix("log")
        .build(data_dir)
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    #[expect(
        clippy::disallowed_methods,
        reason = "the test writes the logs earlier days left"
    )]
    #[test]
    fn a_new_day_drops_the_oldest_logs_and_the_bundle_reads_the_new_one() {
        let dir = tempfile::tempdir().unwrap();
        // The single file earlier desktop releases never trimmed, then nine days of rotated ones.
        std::fs::write(dir.path().join("darksoulseek.log"), "endless").unwrap();
        for day in 1..=9 {
            let name = format!("darksoulseek.2026-01-0{day}.log");
            std::fs::write(dir.path().join(name), "old").unwrap();
        }

        let mut log = super::open(dir.path()).unwrap();
        log.write_all(b"today").unwrap();

        let kept = std::fs::read_dir(dir.path()).unwrap().count();
        assert!(kept <= 7, "{kept} files kept");
        let live = crate::Paths::desktop(dir.path()).log();
        assert_eq!(std::fs::read(live).unwrap(), b"today");
    }
}
