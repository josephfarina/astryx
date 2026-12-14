//! File facts that `std::fs` leaves to each platform. WASI files carry no
//! permission bits and no named-pipe type; each function says what it
//! answers there.

use std::fs::Metadata;
use std::io;
use std::path::Path;

/// The device and inode of the file at `path`, following links: two paths
/// name the same file on disk when these match.
pub fn identity(path: impl AsRef<Path>) -> io::Result<(u64, u64)> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let m = std::fs::metadata(path)?;
        Ok((m.dev(), m.ino()))
    }
    #[cfg(target_os = "wasi")]
    {
        let st = wasi::stat(path.as_ref())?;
        Ok((st.st_dev, st.st_ino))
    }
}

/// `stat.mtimeMs` as Node computes it: the whole seconds times 1000 plus the
/// nanoseconds over 1e6.
pub fn mtime_ms(m: &Metadata) -> f64 {
    let (secs, nanos) = mtime_parts(m);
    secs as f64 * 1e3 + nanos as f64 / 1e6
}

fn mtime_parts(m: &Metadata) -> (i64, i64) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        (m.mtime(), m.mtime_nsec())
    }
    #[cfg(not(unix))]
    {
        // WASI times are nanoseconds after the epoch, never before it.
        match m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()) {
            Some(d) => (d.as_secs() as i64, i64::from(d.subsec_nanos())),
            None => (0, 0),
        }
    }
}

/// The permission bits of `stat.mode` (`& 0o7777`), where the platform keeps
/// them. WASI keeps none, so there the answer is None.
pub fn mode(m: &Metadata) -> Option<u32> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        Some(m.permissions().mode() & 0o7777)
    }
    #[cfg(not(unix))]
    {
        let _ = m;
        None
    }
}

/// `fs.chmodSync(path, mode)`, where the platform keeps permission bits.
pub fn set_mode(path: impl AsRef<Path>, mode: u32) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
        Ok(())
    }
}

/// What a path that is neither a file nor a folder is, as `fs.Stats` tells
/// it apart.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Special {
    NamedPipe,
    Device,
    Socket,
}

/// The special kind of the file at `path` (following links), or None for a
/// file, a folder or anything else. WASI has no named pipes.
pub fn special_kind(path: impl AsRef<Path>) -> Option<Special> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileTypeExt;
        let t = std::fs::metadata(path).ok()?.file_type();
        if t.is_fifo() {
            Some(Special::NamedPipe)
        } else if t.is_char_device() || t.is_block_device() {
            Some(Special::Device)
        } else if t.is_socket() {
            Some(Special::Socket)
        } else {
            None
        }
    }
    #[cfg(target_os = "wasi")]
    {
        let kind = wasi::stat(path.as_ref()).ok()?.st_mode & libc::S_IFMT;
        match kind {
            libc::S_IFIFO => Some(Special::NamedPipe),
            libc::S_IFCHR | libc::S_IFBLK => Some(Special::Device),
            libc::S_IFSOCK => Some(Special::Socket),
            _ => None,
        }
    }
}

/// `fs.symlinkSync(target, path)`.
pub fn symlink(target: impl AsRef<Path>, path: impl AsRef<Path>) -> io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, path)
    }
    #[cfg(target_os = "wasi")]
    {
        let target = wasi::c_path(target.as_ref())?;
        let path = wasi::c_path(path.as_ref())?;
        // SAFETY: two valid NUL-terminated paths.
        if unsafe { libc::symlink(target.as_ptr(), path.as_ptr()) } == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }
}

/// Opens `path` to write it from the start, made with mode 0o644 where modes
/// exist, without following a link at `path` itself (`O_NOFOLLOW`).
pub fn create_no_follow(path: impl AsRef<Path>) -> io::Result<std::fs::File> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o644).custom_flags(libc::O_NOFOLLOW).open(path)
    }
    #[cfg(target_os = "wasi")]
    {
        use std::os::fd::FromRawFd;
        let c = wasi::c_path(path.as_ref())?;
        // SAFETY: a valid NUL-terminated path; the descriptor it returns is
        // owned by the File from here on.
        let fd = unsafe { libc::open(c.as_ptr(), libc::O_WRONLY | libc::O_CREAT | libc::O_TRUNC | libc::O_NOFOLLOW) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(unsafe { std::fs::File::from_raw_fd(fd) })
    }
}

#[cfg(target_os = "wasi")]
mod wasi {
    use std::io;
    use std::path::Path;

    pub fn c_path(p: &Path) -> io::Result<std::ffi::CString> {
        std::ffi::CString::new(p.as_os_str().as_encoded_bytes()).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))
    }

    /// stat(2) through wasi-libc, which fills the file type into `st_mode`.
    pub fn stat(p: &Path) -> io::Result<libc::stat> {
        let c = c_path(p)?;
        // SAFETY: a valid path and a zeroed stat buffer for the call to fill.
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe { libc::stat(c.as_ptr(), &mut st) } == 0 {
            Ok(st)
        } else {
            Err(io::Error::last_os_error())
        }
    }
}
