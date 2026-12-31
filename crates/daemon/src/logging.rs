//! Logging: stderr for `docker logs`, and a rotated file in the data dir for `docker exec cat`.
//!
//! Daily rotation, seven days kept. The file lives beside the store so a support report is one `docker cp` away.

use std::io::Write as _;
use std::path::Path;

use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::writer::MakeWriterExt as _;

/// Subscribes the process: stderr always, the data dir's log file when there is one.
pub(crate) fn init(data_dir: Option<&Path>) {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let Some(dir) = data_dir else {
        tracing_subscriber::fmt().with_env_filter(filter).init();
        return;
    };
    match dss_runtime::log_file::open(dir) {
        Ok(appender) => {
            tracing_subscriber::fmt()
                .with_env_filter(filter)
                .with_writer(std::io::stderr.and(appender))
                .init();
        }
        Err(error) => {
            // A log file is not worth refusing to start over; stderr still has everything.
            tracing_subscriber::fmt().with_env_filter(filter).init();
            let _written = writeln!(std::io::stderr(), "could not open the log file: {error}");
        }
    }
}
