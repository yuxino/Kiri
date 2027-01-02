//! Persistent diagnostics for release builds that do not own a console.

use std::panic;

#[cfg(any(windows, test))]
use std::path::PathBuf;

#[cfg(any(windows, test))]
const WINDOWS_LOG_MAX_BYTES: u64 = 4 * 1024 * 1024;

pub fn init() {
    #[cfg(windows)]
    init_windows_logger();

    #[cfg(not(windows))]
    {
        let _ = env_logger::try_init();
    }

    install_panic_hook();
}

fn install_panic_hook() {
    let previous = panic::take_hook();
    panic::set_hook(Box::new(move |panic_info| {
        let location = panic_info
            .location()
            .map(|location| {
                format!(
                    "{}:{}:{}",
                    location.file(),
                    location.line(),
                    location.column()
                )
            })
            .unwrap_or_else(|| "unknown".to_string());
        let payload = panic_info
            .payload()
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| {
                panic_info
                    .payload()
                    .downcast_ref::<String>()
                    .map(String::as_str)
            })
            .unwrap_or("non-string panic payload");
        log::error!(
            "[panic] thread={} location={} payload={}\n{}",
            std::thread::current().name().unwrap_or("unnamed"),
            location,
            payload,
            std::backtrace::Backtrace::force_capture()
        );
        previous(panic_info);
    }));
}

#[cfg(windows)]
fn init_windows_logger() {
    let mut builder = env_logger::Builder::from_env(
        env_logger::Env::default().filter_or("RUST_LOG", "warn,kiri_lib=info"),
    );
    builder.format_timestamp_millis();

    let log_path = windows_log_dir()
        .ok_or_else(|| std::io::Error::other("Windows local data directory is unavailable"))
        .and_then(|directory| {
            std::fs::create_dir_all(&directory)?;
            attach_windows_log(&mut builder, directory.join("kiri.log"))
        });
    if builder.try_init().is_err() {
        return;
    }
    match log_path {
        Ok(path) => log::info!(
            "[diagnostics] persistent log ready path={} max_bytes={}",
            path.display(),
            WINDOWS_LOG_MAX_BYTES
        ),
        Err(error) => log::error!("[diagnostics] persistent log unavailable: {error}"),
    }
}

#[cfg(windows)]
pub(crate) fn windows_log_dir() -> Option<PathBuf> {
    dirs::data_local_dir().map(|dir| dir.join("io.yuxino.kiri").join("logs"))
}

#[cfg(any(windows, test))]
fn attach_windows_log(
    builder: &mut env_logger::Builder,
    path: PathBuf,
) -> std::io::Result<PathBuf> {
    let mut file = rolling::Log::new(path.clone(), WINDOWS_LOG_MAX_BYTES);
    // Probe the real file before reporting readiness. Keep the pipe installed
    // even on a sharing violation so later records can retry the open.
    let ready = file.ready(0).map(|_| path);
    builder.target(env_logger::Target::Pipe(Box::new(file)));
    ready
}

#[cfg(any(windows, test))]
pub(crate) fn append_windows_error(path: &std::path::Path, line: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    // This sink is independent of env_logger. Serialize the complete
    // check/rotate/append operation, then release the handle between errors.
    static WRITES: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = WRITES.lock().unwrap_or_else(|e| e.into_inner());
    // A tail-expression temporary can outlive the guard in Rust 2021.
    let mut log = rolling::Log::new(path.to_owned(), WINDOWS_LOG_MAX_BYTES);
    log.write_all(line)
}

#[cfg(any(windows, test))]
mod rolling {
    use std::fs::{self, File, OpenOptions};
    use std::io::{self, Read, Seek, SeekFrom, Write};
    use std::path::{Path, PathBuf};

    pub(super) struct Log {
        path: PathBuf,
        limit: u64,
        active: Option<File>,
    }

    fn append_file(path: &Path) -> io::Result<File> {
        let mut options = OpenOptions::new();
        // A helper and its replacement can briefly overlap. Exclude other writers
        // but allow readers and our own rename while this handle still owns the file.
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_SHARE_READ: u32 = 1;
            const FILE_SHARE_DELETE: u32 = 4;
            options.share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE);
        }
        options.create(true).append(true).open(path)
    }

    // An older version could leave an arbitrarily large session in either slot.
    // Publish only a complete tail. Never truncate an active file in place.
    fn bound_archive(path: &Path, limit: u64) -> io::Result<()> {
        let mut file = match File::open(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            other => other?,
        };
        let size = file.metadata()?.len();
        if size <= limit {
            return Ok(());
        }
        file.seek(SeekFrom::Start(size - limit))?;
        let mut tail = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
        if io::copy(&mut file.take(limit), &mut tail)? != limit {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        tail.flush()?;
        tail.persist(path).map_err(|e| e.error)?;
        Ok(())
    }

    impl Log {
        pub(super) fn new(path: PathBuf, limit: u64) -> Self {
            Self {
                path,
                limit,
                active: None,
            }
        }

        pub(super) fn ready(&mut self, bytes: u64) -> io::Result<&mut File> {
            if self.active.is_none() {
                let file = append_file(&self.path)?;
                let previous = self.path.with_extension("previous.log");
                if file.metadata()?.len() > self.limit {
                    fs::rename(&self.path, &previous)?;
                    drop(file);
                    bound_archive(&previous, self.limit)?;
                    self.active = Some(append_file(&self.path)?);
                } else {
                    // A busy archive must not prevent opening the current log.
                    // Even an oversized legacy backup can wait for replacement.
                    self.active = Some(file);
                }
            }
            if self.active.as_ref().unwrap().metadata()?.len() > self.limit - bytes {
                // Replace in one rename. If it fails, both slots remain untouched.
                fs::rename(&self.path, self.path.with_extension("previous.log"))?;
                self.active = None;
                self.active = Some(append_file(&self.path)?);
            }
            Ok(self.active.as_mut().unwrap())
        }

        // env_logger 0.11 sends a whole formatted record to the pipe under a mutex.
        fn record(
            &mut self,
            buf: &[u8],
            write: impl FnOnce(&mut File, &[u8]) -> io::Result<()>,
        ) -> io::Result<()> {
            if buf.is_empty() {
                return Ok(());
            }
            let limit = self.limit as usize;
            let mut shortened;
            let bytes = if buf.len() > limit {
                let marker = b"... [truncated]\n";
                let mut end = limit.saturating_sub(marker.len());
                while end > 0 && buf[end] & 0xc0 == 0x80 {
                    end -= 1;
                }
                shortened = Vec::with_capacity(limit);
                shortened.extend_from_slice(&buf[..end]);
                shortened.extend_from_slice(&marker[marker.len().saturating_sub(limit)..]);
                &shortened[..]
            } else {
                buf
            };
            let result = self.ready(bytes.len() as u64).and_then(|file| {
                write(file, bytes)?;
                file.flush()
            });
            if result.is_err() {
                // Never replay a possibly partial record. Reopen the current
                // path on the next record instead of retaining a failed handle.
                self.active = None;
            }
            result
        }
    }

    impl Write for Log {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.record(bytes, File::write_all)?;
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            match &mut self.active {
                Some(f) => f.flush(),
                None => Ok(()),
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn persistent_log_keeps_one_previous_bounded_file() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("kiri.log");
            let previous = path.with_extension("previous.log");
            fs::write(&previous, b"old previous").unwrap();
            fs::write(&path, b"new oversized log").unwrap();

            let mut log = Log::new(path.clone(), 4);
            log.write_all(b"now").unwrap();
            assert_eq!(fs::read(&path).unwrap(), b"now");
            assert_eq!(fs::read(previous).unwrap(), b" log");
        }

        #[test]
        fn persistent_log_does_not_rotate_at_the_limit() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("kiri.log");
            fs::write(&path, b"1234").unwrap();
            let mut log = Log::new(path.clone(), 4);
            log.ready(0).unwrap();
            assert_eq!(fs::read(&path).unwrap(), b"1234");
            assert!(!path.with_extension("previous.log").exists());
        }

        #[test]
        fn long_session_rotates_before_the_record_that_crosses_the_limit() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("kiri.log");
            let previous = path.with_extension("previous.log");
            let mut log = Log::new(path.clone(), 8);
            for i in 0..40 {
                log.write_all(format!("{i:03}\n").as_bytes()).unwrap();
                assert!(path.metadata().unwrap().len() <= 8);
            }
            assert_eq!(fs::read(&path).unwrap(), b"038\n039\n");
            assert_eq!(fs::read(previous).unwrap(), b"036\n037\n");
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
        }

        #[test]
        fn restart_defers_legacy_archive_replacement_until_rotation() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("kiri.log");
            let previous = path.with_extension("previous.log");
            fs::write(&previous, b"past\nlast\n").unwrap();
            fs::write(&path, b"live").unwrap();
            Log::new(path.clone(), 5).write_all(b"\n").unwrap();
            assert_eq!(fs::read(&previous).unwrap(), b"past\nlast\n");
            assert_eq!(fs::read(&path).unwrap(), b"live\n");
            Log::new(path.clone(), 5).write_all(b"next\n").unwrap();
            assert_eq!(fs::read(previous).unwrap(), b"live\n");
            assert_eq!(fs::read(path).unwrap(), b"next\n");
        }

        #[test]
        fn oversized_record_is_marked_and_keeps_valid_utf8() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("kiri.log");
            let mut log = Log::new(path.clone(), 24);
            log.write_all("panic:示例 with a very long payload".as_bytes())
                .unwrap();
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                "panic:... [truncated]\n"
            );
            log.write_all(b"ok\n").unwrap();
            assert_eq!(fs::read(path).unwrap(), b"ok\n");
        }

        #[test]
        fn storage_full_after_partial_write_recovers_without_overflow() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("kiri.log");
            let mut log = Log::new(path.clone(), 8);
            log.write_all(b"abc").unwrap();
            let error = log
                .record(b"12345", |f, buf| {
                    f.write_all(&buf[..3])?;
                    Err(io::ErrorKind::StorageFull.into())
                })
                .unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::StorageFull);
            assert!(log.active.is_none());
            assert_eq!(fs::read(&path).unwrap(), b"abc123");
            log.write_all(b"xyz").unwrap();
            assert_eq!(
                fs::read(path.with_extension("previous.log")).unwrap(),
                b"abc123"
            );
            assert_eq!(fs::read(path).unwrap(), b"xyz");
        }

        #[test]
        fn failed_rotation_keeps_current_and_retries_on_next_record() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("kiri.log");
            let previous = path.with_extension("previous.log");
            let mut log = Log::new(path.clone(), 4);
            log.write_all(b"1234").unwrap();
            fs::create_dir(&previous).unwrap();
            assert!(log.write_all(b"abc").is_err());
            assert_eq!(fs::read(&path).unwrap(), b"1234");
            assert!(previous.is_dir());
            fs::remove_dir(&previous).unwrap();
            log.write_all(b"next").unwrap();
            assert_eq!(fs::read(&previous).unwrap(), b"1234");
            assert_eq!(fs::read(&path).unwrap(), b"next");
        }

        #[test]
        fn failed_open_does_not_report_ready_and_next_record_can_reopen() {
            use log::Log as _;
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("kiri.log");
            fs::create_dir(&path).unwrap();
            let mut builder = env_logger::Builder::new();
            builder.format(|out, row| writeln!(out, "{}", row.args()));
            assert!(super::super::attach_windows_log(&mut builder, path.clone()).is_err());
            let logger = builder.build();
            fs::remove_dir(&path).unwrap();
            logger.log(
                &log::Record::builder()
                    .level(log::Level::Error)
                    .args(format_args!("retry"))
                    .build(),
            );
            assert_eq!(fs::read(path).unwrap(), b"retry\n");
        }

        #[test]
        fn error_records_rotate_independently_and_repeats_survive() {
            use super::super::{append_windows_error, WINDOWS_LOG_MAX_BYTES};
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("errors.log");
            let previous = path.with_extension("previous.log");
            File::create(&path)
                .unwrap()
                .set_len(WINDOWS_LOG_MAX_BYTES - 2)
                .unwrap();
            append_windows_error(&path, b"x\n").unwrap();
            assert!(!previous.exists());
            append_windows_error(&path, b"x\n").unwrap();
            append_windows_error(&path, b"x\n").unwrap();
            assert_eq!(previous.metadata().unwrap().len(), WINDOWS_LOG_MAX_BYTES);
            assert_eq!(fs::read(path).unwrap(), b"x\nx\n");
        }

        #[test]
        fn concurrent_errors_append_whole_records() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("errors.log");
            let barrier = std::sync::Barrier::new(4);
            std::thread::scope(|scope| {
                for _ in 0..4 {
                    scope.spawn(|| {
                        barrier.wait();
                        for _ in 0..16 {
                            super::super::append_windows_error(&path, b"same\n").unwrap();
                        }
                    });
                }
            });
            assert_eq!(fs::read(path).unwrap(), b"same\n".repeat(64));
        }

        #[test]
        fn blocked_archive_only_matters_at_rotation_even_after_reopen() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("kiri.log");
            let previous = path.with_extension("previous.log");
            fs::create_dir(&previous).unwrap();
            fs::write(previous.join("marker"), b"keep").unwrap();

            Log::new(path.clone(), 4).write_all(b"ab").unwrap();
            let mut log = Log::new(path.clone(), 4);
            log.ready(0).unwrap();
            log.write_all(b"cd").unwrap();
            assert!(log.write_all(b"e").is_err());
            assert_eq!(fs::read(&path).unwrap(), b"abcd");
            assert_eq!(fs::read(previous.join("marker")).unwrap(), b"keep");

            fs::rename(&previous, dir.path().join("aside")).unwrap();
            log.write_all(b"f").unwrap();
            assert_eq!(fs::read(previous).unwrap(), b"abcd");
            assert_eq!(fs::read(path).unwrap(), b"f");
        }

        #[cfg(windows)]
        #[test]
        fn locked_backup_does_not_block_live_or_reopened_error_writes() {
            use super::super::{append_windows_error, WINDOWS_LOG_MAX_BYTES};
            use std::os::windows::fs::OpenOptionsExt;
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("errors.log");
            let previous = path.with_extension("previous.log");
            File::create(&path)
                .unwrap()
                .set_len(WINDOWS_LOG_MAX_BYTES - 2)
                .unwrap();
            fs::write(&previous, b"keep").unwrap();
            let lock = OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(&previous)
                .unwrap();

            append_windows_error(&path, b"a").unwrap();
            append_windows_error(&path, b"b").unwrap();
            assert!(append_windows_error(&path, b"c").is_err());
            assert_eq!(path.metadata().unwrap().len(), WINDOWS_LOG_MAX_BYTES);
            drop(lock);
            assert_eq!(fs::read(&previous).unwrap(), b"keep");
            append_windows_error(&path, b"d").unwrap();
            assert!(fs::read(&previous).unwrap().ends_with(b"ab"));
            assert_eq!(fs::read(path).unwrap(), b"d");
        }

        #[cfg(windows)]
        #[test]
        fn concurrent_writer_retries_after_owner_exits() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("kiri.log");
            let mut owner = Log::new(path.clone(), 4);
            let mut next = Log::new(path.clone(), 4);
            owner.write_all(b"1234").unwrap();
            assert!(next.write_all(b"next").is_err());
            assert_eq!(fs::read(&path).unwrap(), b"1234");
            drop(owner);
            next.write_all(b"next").unwrap();
            assert_eq!(
                fs::read(path.with_extension("previous.log")).unwrap(),
                b"1234"
            );
            assert_eq!(fs::read(path).unwrap(), b"next");
        }
    }
}
