//! Raw deflate and inflate through the zlib that Node bundles (built from
//! `vendor/zlib` by `build.rs`). `deflate_raw` emits the same bytes as Node's
//! `zlib.deflateRawSync(data, { level })`, so sizes the clone reports (for
//! example a packed tarball's gzip size) match the JavaScript CLI's.

use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void};
use std::io;

#[repr(C)]
struct ZStream {
    next_in: *const u8,
    avail_in: c_uint,
    total_in: c_ulong,
    next_out: *mut u8,
    avail_out: c_uint,
    total_out: c_ulong,
    msg: *const c_char,
    state: *mut c_void,
    zalloc: Option<unsafe extern "C" fn(*mut c_void, c_uint, c_uint) -> *mut c_void>,
    zfree: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
    opaque: *mut c_void,
    data_type: c_int,
    adler: c_ulong,
    reserved: c_ulong,
}

const Z_OK: c_int = 0;
const Z_STREAM_END: c_int = 1;
const Z_BUF_ERROR: c_int = -5;
const Z_NO_FLUSH: c_int = 0;
const Z_FINISH: c_int = 4;
const Z_DEFLATED: c_int = 8;
const Z_DEFAULT_STRATEGY: c_int = 0;
/// Negative window bits select a raw stream (no zlib header or trailer).
const RAW_WINDOW_BITS: c_int = -15;
/// zlib's and Node's default.
const MEM_LEVEL: c_int = 8;

extern "C" {
    fn zlibVersion() -> *const c_char;
    fn deflateInit2_(
        strm: *mut ZStream,
        level: c_int,
        method: c_int,
        window_bits: c_int,
        mem_level: c_int,
        strategy: c_int,
        version: *const c_char,
        stream_size: c_int,
    ) -> c_int;
    fn deflate(strm: *mut ZStream, flush: c_int) -> c_int;
    fn deflateBound(strm: *mut ZStream, source_len: c_ulong) -> c_ulong;
    fn deflateEnd(strm: *mut ZStream) -> c_int;
    fn inflateInit2_(strm: *mut ZStream, window_bits: c_int, version: *const c_char, stream_size: c_int) -> c_int;
    fn inflate(strm: *mut ZStream, flush: c_int) -> c_int;
    fn inflateEnd(strm: *mut ZStream) -> c_int;
}

#[derive(Clone, Copy)]
enum Kind {
    Deflate,
    Inflate,
}

/// An initialized stream; ends it on drop. Boxed so its address stays fixed:
/// zlib's state points back at the stream.
struct Stream {
    z: Box<ZStream>,
    kind: Kind,
}

impl Stream {
    fn new(kind: Kind, level: c_int) -> io::Result<Self> {
        // SAFETY: an all-zero z_stream is the documented initial state (null
        // buffers and default allocators).
        let mut z: Box<ZStream> = Box::new(unsafe { std::mem::zeroed() });
        // The init calls check the caller's version against the library's;
        // this crate declares the stream layout itself, so it passes the
        // library's own.
        // SAFETY: returns a static NUL-terminated string.
        let version = unsafe { zlibVersion() };
        let size = std::mem::size_of::<ZStream>() as c_int;
        // SAFETY: `z` is a valid, zeroed stream that outlives the call.
        let ret = unsafe {
            match kind {
                Kind::Deflate => deflateInit2_(&mut *z, level, Z_DEFLATED, RAW_WINDOW_BITS, MEM_LEVEL, Z_DEFAULT_STRATEGY, version, size),
                Kind::Inflate => inflateInit2_(&mut *z, RAW_WINDOW_BITS, version, size),
            }
        };
        if ret != Z_OK {
            return Err(error("init", ret, &z));
        }
        Ok(Stream { z, kind })
    }

    /// Feeds all of `input` and collects output until the stream ends.
    /// Returns an error if the stream does not end with the input.
    fn run(&mut self, input: &[u8], mut out: Vec<u8>) -> io::Result<Vec<u8>> {
        let mut consumed = 0usize;
        loop {
            let rest = &input[consumed..];
            let avail_in = rest.len().min(c_uint::MAX as usize);
            if out.capacity() == out.len() {
                out.reserve(out.len().max(1 << 16));
            }
            let spare = (out.capacity() - out.len()).min(c_uint::MAX as usize);
            let z = &mut *self.z;
            z.next_in = rest.as_ptr();
            z.avail_in = avail_in as c_uint;
            // SAFETY: the pointer addresses `spare` bytes of `out`'s spare capacity.
            z.next_out = unsafe { out.as_mut_ptr().add(out.len()) };
            z.avail_out = spare as c_uint;
            let flush = if avail_in == rest.len() { Z_FINISH } else { Z_NO_FLUSH };
            // SAFETY: the stream is initialized and both buffers are valid for
            // the lengths given.
            let ret = unsafe {
                match self.kind {
                    Kind::Deflate => deflate(z, flush),
                    Kind::Inflate => inflate(z, flush),
                }
            };
            let read = avail_in - z.avail_in as usize;
            let written = spare - z.avail_out as usize;
            consumed += read;
            // SAFETY: zlib initialized `written` bytes after the old length.
            unsafe { out.set_len(out.len() + written) };
            match ret {
                Z_STREAM_END => return Ok(out),
                Z_OK => {}
                // No progress was possible: more output room helps, but with
                // all input consumed the input stream is truncated.
                Z_BUF_ERROR if consumed < input.len() || out.capacity() == out.len() => {}
                Z_BUF_ERROR => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "deflate stream ends early")),
                _ => return Err(error("stream", ret, z)),
            }
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: the stream was initialized by the matching init call.
        unsafe {
            match self.kind {
                Kind::Deflate => deflateEnd(&mut *self.z),
                Kind::Inflate => inflateEnd(&mut *self.z),
            };
        }
    }
}

fn error(stage: &str, code: c_int, z: &ZStream) -> io::Error {
    let msg = if z.msg.is_null() {
        String::new()
    } else {
        // SAFETY: zlib sets `msg` to a static NUL-terminated string.
        unsafe { std::ffi::CStr::from_ptr(z.msg) }.to_string_lossy().into_owned()
    };
    io::Error::new(io::ErrorKind::InvalidData, format!("zlib {stage} error {code}: {msg}"))
}

/// Raw deflate of `data` at `level` (0–9), as Node's
/// `zlib.deflateRawSync(data, { level })` produces it.
pub fn deflate_raw(data: &[u8], level: u32) -> io::Result<Vec<u8>> {
    let level = c_int::try_from(level).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "bad level"))?;
    let mut s = Stream::new(Kind::Deflate, level)?;
    // SAFETY: the stream is initialized.
    let bound = unsafe { deflateBound(&mut *s.z, data.len() as c_ulong) } as usize;
    s.run(data, Vec::with_capacity(bound))
}

/// Raw inflate of `data`; `size_hint` presizes the output.
pub fn inflate_raw(data: &[u8], size_hint: usize) -> io::Result<Vec<u8>> {
    Stream::new(Kind::Inflate, 0)?.run(data, Vec::with_capacity(size_hint))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let inputs: [&[u8]; 4] = [b"", b"a", &[7u8; 100_000], b"hello hello hello world"];
        for input in inputs {
            for level in [0, 1, 6, 9] {
                let packed = deflate_raw(input, level).unwrap();
                assert_eq!(inflate_raw(&packed, 0).unwrap(), input);
            }
        }
    }

    #[test]
    fn empty_input_is_the_empty_final_block() {
        assert_eq!(deflate_raw(b"", 9).unwrap(), [0x03, 0x00]);
    }

    #[test]
    fn truncated_and_corrupt_input_fail() {
        let packed = deflate_raw(&[42u8; 10_000], 9).unwrap();
        assert!(inflate_raw(&packed[..packed.len() - 1], 0).is_err());
        assert!(inflate_raw(&[0xff, 0xff, 0xff], 0).is_err());
    }
}
