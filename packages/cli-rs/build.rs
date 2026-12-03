//! Builds the zlib that Node bundles (vendor/zlib), so deflate output matches
//! Node's byte for byte. The targets, defines and sources follow Node's
//! deps/zlib/zlib.gyp. Linux x64 takes its SIMD path; every other target takes
//! its portable (CPU_NO_SIMD) path. Both paths emit the same deflate stream:
//! the SIMD code only speeds up checksums, window sliding and inflate.
//!
//! Only the sources that the crate's raw deflate and inflate need are built
//! and vendored: the gz*, compress, uncompr and infback entry points are left
//! out.

use std::path::{Path, PathBuf};

const ROOT: &str = "vendor/zlib";

/// The `zlib` target's own sources, less the unused entry points.
const ZLIB_SOURCES: &[&str] = &[
    "adler32.c",
    "cpu_features.c",
    "crc32.c",
    "deflate.c",
    "inffast.c",
    "inftrees.c",
    "trees.c",
    "zutil.c",
];

fn base(root: &Path) -> cc::Build {
    let mut b = cc::Build::new();
    b.include(root).warnings(false).flag_if_supported("-Wno-implicit-fallthrough");
    b
}

fn main() {
    let root = PathBuf::from(ROOT);
    println!("cargo:rerun-if-changed={ROOT}");
    println!("cargo:rerun-if-changed=build.rs");

    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let simd = arch == "x86_64" && os == "linux";

    let mut zlib = base(&root);
    zlib.define("HAVE_HIDDEN", None);
    zlib.files(ZLIB_SOURCES.iter().map(|s| root.join(s)));

    if simd {
        // zlib_adler32_simd: the only target built with -mssse3.
        let mut adler = base(&root);
        adler
            .define("ADLER32_SIMD_SSSE3", None)
            .define("X86_NOT_WINDOWS", None)
            .flag("-mssse3")
            .file(root.join("adler32_simd.c"));

        // zlib_data_chunk_simd: the chunked inflate replaces inflate.c.
        let mut chunk = base(&root);
        chunk
            .define("INFLATE_CHUNK_SIMD_SSE2", None)
            .define("INFLATE_CHUNK_READ_64LE", None)
            .file(root.join("contrib/optimizations/inffast_chunk.c"))
            .file(root.join("contrib/optimizations/inflate.c"));

        // zlib: its own defines plus the ones its dependencies export.
        // crc32_simd stays out, as Node leaves it out.
        zlib.define("ADLER32_SIMD_SSSE3", None)
            .define("X86_NOT_WINDOWS", None)
            .define("INFLATE_CHUNK_SIMD_SSE2", None)
            .define("DEFLATE_SLIDE_HASH_SSE2", None)
            .define("INFLATE_CHUNK_READ_64LE", None);

        // One archive for all three targets: they call each other.
        zlib.objects(adler.compile_intermediates()).objects(chunk.compile_intermediates());
    } else {
        zlib.define("CPU_NO_SIMD", None).file(root.join("inflate.c"));
    }

    zlib.compile("node_zlib");
}
