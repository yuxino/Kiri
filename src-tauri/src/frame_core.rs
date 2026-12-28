//! One private, same-volume copy-on-write snapshot per open Mac video.
//! There is deliberately no byte-copy fallback or caller-supplied path.
use std::{
    ffi::{c_char, c_void, CString},
    fs::{self, File, Metadata},
    io,
    os::unix::{
        ffi::OsStrExt,
        fs::{DirBuilderExt, MetadataExt},
        io::AsRawFd,
    },
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

type WriteFrame =
    unsafe extern "C" fn(*mut c_void, i64, i32, i64, i32, u32, u32, usize, *const u8) -> bool;
extern "C" {
    fn fclonefileat(from: i32, to: i32, name: *const c_char, flags: u32) -> i32;
    fn kiri_frame_new() -> *mut c_void;
    fn kiri_frame_free(task: *mut c_void);
    fn kiri_frame_cancel(task: *mut c_void);
    fn kiri_frame_read(
        task: *mut c_void,
        path: *const c_char,
        target: i64,
        deliver: WriteFrame,
        ctx: *mut c_void,
    ) -> bool;
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Stamp(u64, u64, u64, i64, i64, i64, i64);
impl Stamp {
    pub fn of(m: &Metadata) -> Option<Self> {
        (m.is_file() && m.len() > 0).then(|| {
            Self(
                m.dev(),
                m.ino(),
                m.len(),
                m.mtime(),
                m.mtime_nsec(),
                m.ctime(),
                m.ctime_nsec(),
            )
        })
    }
    pub fn matches(&self, path: &Path) -> bool {
        fs::symlink_metadata(path)
            .ok()
            .and_then(|m| Self::of(&m))
            .as_ref()
            == Some(self)
    }
}
struct PrivateFile(PathBuf, AtomicBool);
impl PrivateFile {
    fn release(&self) {
        if self.1.swap(true, Ordering::AcqRel) {
            return;
        }
        let _ = fs::remove_file(&self.0);
        if let Some(dir) = self.0.parent() {
            let _ = fs::remove_dir(dir);
        }
    }
}

impl Drop for PrivateFile {
    fn drop(&mut self) {
        self.release()
    }
}
pub struct Job {
    seq: u64,
    ptr: *mut c_void,
    cancelled: AtomicBool,
}
// The native token is retained until the last Arc drops. Its reader pointer
// and cancellation flag are protected by @synchronized on the native side.
unsafe impl Send for Job {}
unsafe impl Sync for Job {}
impl Job {
    fn cancel(&self) {
        if !self.cancelled.swap(true, Ordering::AcqRel) {
            unsafe { kiri_frame_cancel(self.ptr) }
        }
    }
    fn stopped(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        unsafe { kiri_frame_free(self.ptr) }
    }
}
#[derive(Default)]
struct Cursor {
    closed: bool,
    latest: u64,
    running: Option<Arc<Job>>,
}

pub struct Preview {
    pub version: String,
    pub generation: (u128, u128),
    pub original: Stamp,
    pub quicktime: bool,
    private: PrivateFile,
    frozen: Stamp,
    cursor: Mutex<Cursor>,
    // Superseded jobs exit before another reader starts using decoder memory.
    serial: Mutex<()>,
}

impl Preview {
    pub fn open(
        root: &Path,
        version: String,
        generation: (u128, u128),
        source: File,
        quicktime: bool,
    ) -> io::Result<Self> {
        if version.len() != 36 || !version.bytes().all(|x| x.is_ascii_hexdigit() || x == b'-') {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let original = Stamp::of(&source.metadata()?).ok_or(io::ErrorKind::InvalidInput)?;
        let dir = root.join(format!("kiri-preview-{version}"));
        fs::DirBuilder::new().mode(0o700).create(&dir)?;
        let name = if quicktime { "frame.mov" } else { "frame.mp4" };
        let private = PrivateFile(dir.join(name), AtomicBool::new(false));
        let parent = File::open(&dir)?;
        let leaf = CString::new(name).unwrap();
        if unsafe { fclonefileat(source.as_raw_fd(), parent.as_raw_fd(), leaf.as_ptr(), 0) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let frozen =
            Stamp::of(&fs::symlink_metadata(&private.0)?).ok_or(io::ErrorKind::InvalidData)?;
        if Stamp::of(&source.metadata()?).as_ref() != Some(&original)
            || original.2 != frozen.2
            || original.1 == frozen.1
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Self {
            version,
            generation,
            original,
            quicktime,
            private,
            frozen,
            cursor: Mutex::default(),
            serial: Mutex::new(()),
        })
    }

    pub fn current(&self, path: &Path, generation: (u128, u128)) -> bool {
        generation == self.generation
            && self.original.matches(path)
            && self.frozen.matches(&self.private.0)
            && self.cursor.lock().is_ok_and(|s| !s.closed)
    }

    // Reopen only our private object. Range handlers need independent offsets.
    pub fn range_file(&self) -> Option<File> {
        if !self.frozen.matches(&self.private.0) || self.cursor.lock().ok()?.closed {
            return None;
        }
        let f = File::open(&self.private.0).ok()?;
        (Stamp::of(&f.metadata().ok()?)? == self.frozen).then_some(f)
    }
    pub fn begin(&self, seq: u64) -> Option<Arc<Job>> {
        let mut s = self.cursor.lock().ok()?;
        if s.closed || seq <= s.latest {
            return None;
        }
        if let Some(old) = s.running.take() {
            old.cancel()
        }
        s.latest = seq;
        let ptr = unsafe { kiri_frame_new() };
        if ptr.is_null() {
            return None;
        }
        let job = Arc::new(Job {
            seq,
            ptr,
            cancelled: AtomicBool::new(false),
        });
        s.running = Some(job.clone());
        Some(job)
    }
    // A cancellation can arrive before a queued read. Retire that sequence
    // without letting an old cancellation kill a newer request.
    pub fn cancel(&self, seq: u64) {
        if let Ok(mut s) = self.cursor.lock() {
            if seq < s.latest {
                return;
            }
            s.latest = seq;
            if let Some(job) = s.running.take() {
                job.cancel()
            }
        }
    }
    pub fn close(&self) {
        if let Ok(mut s) = self.cursor.lock() {
            s.closed = true;
            if let Some(job) = s.running.take() {
                job.cancel()
            }
        }
        // A worker may still own the Arc. Revoke the private name immediately.
        self.private.release();
    }
    pub fn decode(&self, job: &Arc<Job>, target: i64) -> Option<Vec<u8>> {
        if target < 0 || job.stopped() {
            return None;
        }
        let _only = self.serial.lock().ok()?;
        if job.stopped() || !self.frozen.matches(&self.private.0) {
            return None;
        }
        let path = CString::new(self.private.0.as_os_str().as_bytes()).ok()?;
        let mut out = Packet {
            job,
            bytes: self.version.as_bytes().to_vec(),
        };
        out.bytes.extend(job.seq.to_le_bytes());
        out.bytes.extend(target.to_le_bytes());
        let ok = unsafe {
            kiri_frame_read(
                job.ptr,
                path.as_ptr(),
                target,
                deliver,
                (&mut out as *mut Packet).cast(),
            )
        };
        (ok && !job.stopped() && out.bytes.len() > 84 && self.frozen.matches(&self.private.0))
            .then_some(out.bytes)
    }
    pub fn finish(&self, job: &Arc<Job>, packet: Option<Vec<u8>>) -> Option<Vec<u8>> {
        let mut s = self.cursor.lock().ok()?;
        if s.closed || job.stopped() || !Arc::ptr_eq(s.running.as_ref()?, job) {
            return None;
        }
        s.running = None;
        packet
    }
}
impl Drop for Preview {
    fn drop(&mut self) {
        self.close()
    }
}

struct Packet<'a> {
    job: &'a Job,
    bytes: Vec<u8>,
}
unsafe extern "C" fn deliver(
    ctx: *mut c_void,
    a: i64,
    b: i32,
    c: i64,
    d: i32,
    w: u32,
    h: u32,
    stride: usize,
    src: *const u8,
) -> bool {
    let p = unsafe { &mut *ctx.cast::<Packet>() };
    if p.job.stopped()
        || w == 0
        || h == 0
        || w > 4096
        || h > 4096
        || w * h > 4096 * 2160
        || stride < (w as usize) * 4
        || src.is_null()
    {
        return false;
    }
    if p.bytes
        .try_reserve_exact(32 + 4 * (w * h) as usize)
        .is_err()
    {
        return false;
    }
    p.bytes.extend(a.to_le_bytes());
    p.bytes.extend(b.to_le_bytes());
    p.bytes.extend(c.to_le_bytes());
    p.bytes.extend(d.to_le_bytes());
    p.bytes.extend(w.to_le_bytes());
    p.bytes.extend(h.to_le_bytes());
    for row in 0..h as usize {
        if p.job.stopped() {
            return false;
        }
        let line = unsafe { std::slice::from_raw_parts(src.add(row * stride), w as usize * 4) };
        for q in line.chunks_exact(4) {
            p.bytes.extend_from_slice(&[q[2], q[1], q[0], q[3]])
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn with_preview(check: impl FnOnce(&Preview, &Path)) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source.mp4");
        fs::write(&path, b"source-A").unwrap();
        let source = File::open(&path).unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        match Preview::open(dir.path(), id, (5, 9), source, false) {
            Ok(preview) => check(&preview, &path),
            Err(e) if matches!(e.raw_os_error(), Some(18 | 45 | 102)) => {
                eprintln!("No same-volume clone support: {e}");
            }
            Err(e) => panic!("could not open preview: {e}"),
        }
    }

    #[test]
    fn same_name_replacement_cannot_retarget_the_open_source() {
        with_preview(|p, path| {
            assert!(p.current(path, (5, 9)));
            assert!(!p.current(path, (5, 10)));
            let other = path.with_extension("new");
            fs::write(&other, b"source-B").unwrap();
            let mut range = p.range_file().unwrap();
            fs::rename(other, path).unwrap();
            assert!(!p.current(path, (5, 9)));
            let mut bytes = Vec::new();
            range.read_to_end(&mut bytes).unwrap();
            assert_eq!(bytes, b"source-A");
            p.close();
            assert!(p.range_file().is_none());
            assert!(!p.private.0.exists());
            assert_eq!(fs::read(path).unwrap(), b"source-B");
        });
    }

    #[test]
    fn cancellation_and_close_also_fence_already_produced_results() {
        with_preview(|p, _| {
            p.cancel(2);
            assert!(p.begin(2).is_none());
            let earlier = p.begin(3).unwrap();
            let later = p.begin(4).unwrap();
            p.cancel(3);
            assert!(earlier.stopped());
            assert!(p.finish(&earlier, Some(vec![1])).is_none());
            assert_eq!(p.finish(&later, Some(vec![2])), Some(vec![2]));
            let last = p.begin(5).unwrap();
            p.close();
            assert!(last.stopped());
            assert!(p.finish(&last, Some(vec![3])).is_none());
            assert!(p.begin(6).is_none());
        });
    }
}
