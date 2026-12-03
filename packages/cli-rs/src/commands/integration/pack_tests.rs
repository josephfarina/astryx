//! Checks the clone's deflate and `npm pack` output against Node itself.
//!
//! Set `NODE_ORACLE` to a Node binary (the version in the repository's
//! `.nvmrc`); the npm that ships with it must sit beside it as `npm`. Without
//! it these tests skip. `PACK_ORACLE_DIRS` (paths joined by `:`) adds package
//! folders to the pack check, for example a built `packages/core`.

use std::path::{Path, PathBuf};
use std::process::Command;

fn oracle_node() -> Option<PathBuf> {
    std::env::var_os("NODE_ORACLE").map(PathBuf::from)
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("astryx-rs-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

/// A tar of a repository folder, sorted so it is the same on every run.
fn tar_of(rel: &str) -> Vec<u8> {
    let out = Command::new("tar")
        .args(["--sort=name", "--owner=0", "--group=0", "--numeric-owner", "--mtime=@0", "-cf", "-", rel])
        .current_dir(repo_root())
        .output()
        .expect("tar runs");
    assert!(out.status.success(), "tar {rel}: {}", String::from_utf8_lossy(&out.stderr));
    out.stdout
}

/// Deterministic pseudo-random bytes (xorshift64).
fn noise(len: usize, mut seed: u64) -> Vec<u8> {
    (0..len)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed as u8
        })
        .collect()
}

#[test]
fn deflate_matches_node() {
    let Some(node) = oracle_node() else { return };
    let mut corpus: Vec<(String, Vec<u8>)> = vec![
        ("empty".into(), Vec::new()),
        ("one-byte".into(), vec![b'x']),
        ("zeros-1m".into(), vec![0; 1 << 20]),
        ("repeat-phrase".into(), b"the quick brown fox ".repeat(50_000)),
        ("repeat-period-3".into(), b"abc".repeat(300_000)),
        ("random-200k".into(), noise(200_000, 0x9e37_79b9_7f4a_7c15)),
        ("random-text".into(), noise(500_000, 7).iter().map(|b| b"etaoin shrdlu\n"[(*b % 14) as usize]).collect()),
    ];
    for rel in ["packages/cli/assets/docs", "packages/cli-rs/src", "packages/core/src", "docs"] {
        if repo_root().join(rel).is_dir() {
            corpus.push((format!("tar-{}", rel.replace('/', "-")), tar_of(rel)));
        }
    }
    let dir = scratch("deflate-oracle");
    for (name, data) in &corpus {
        std::fs::write(dir.join(format!("{name}.bin")), data).unwrap();
    }
    let script = "const fs = require('fs'), path = require('path'), zlib = require('zlib');\
        const dir = process.argv[1];\
        for (const f of fs.readdirSync(dir).filter((f) => f.endsWith('.bin'))) {\
          const out = zlib.deflateRawSync(fs.readFileSync(path.join(dir, f)), { level: 9 });\
          fs.writeFileSync(path.join(dir, f.replace(/\\.bin$/, '.node')), out);\
        }";
    let status = Command::new(&node).arg("-e").arg(script).arg(&dir).status().expect("node runs");
    assert!(status.success());
    for (name, data) in &corpus {
        let want = std::fs::read(dir.join(format!("{name}.node"))).unwrap();
        let got = crate::zlib::deflate_raw(data, 9).unwrap();
        assert!(got == want, "{name}: {} bytes in, clone {} vs node {} bytes out", data.len(), got.len(), want.len());
        eprintln!("deflate {name}: {} -> {} bytes, identical", data.len(), got.len());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Small packages that exercise the packer: plain files, nested folders, a
/// `files` list, binary content and an incompressible file.
fn synthetic_packages(root: &Path) -> Vec<PathBuf> {
    let write = |p: PathBuf, data: &[u8]| {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, data).unwrap();
    };
    let tiny = root.join("tiny");
    write(tiny.join("package.json"), br#"{"name":"tiny","version":"1.0.0"}"#);
    write(tiny.join("index.js"), b"module.exports = 1;\n");

    let nested = root.join("nested");
    write(nested.join("package.json"), br#"{"name":"@scope/nested","version":"0.3.1","files":["lib","README.md"]}"#);
    write(nested.join("README.md"), "# nested\n\nA package with folders.\n".repeat(40).as_bytes());
    for i in 0..30 {
        let body = format!("export const value{i} = {i};\nexport function f{i}(x) {{ return x * {i}; }}\n").repeat(i + 1);
        write(nested.join(format!("lib/part{}/mod{i}.js", i % 4)), body.as_bytes());
    }
    write(nested.join("skipped/notes.txt"), b"not in files\n");

    let binary = root.join("binary");
    write(binary.join("package.json"), br#"{"name":"binary","version":"2.0.0-beta.1"}"#);
    write(binary.join("noise.bin"), &noise(150_000, 42));
    write(binary.join("zeros.bin"), &vec![0; 300_000]);
    write(binary.join("text.txt"), b"lorem ipsum dolor sit amet ".repeat(4_000).as_slice());

    // Paths at and past the ustar limits: exactly 100 bytes with the
    // `package/` prefix (node-tar splits it), a long path that splits into
    // prefix and name, a name too long for the name field, a path too deep
    // for the prefix field, and a non-ASCII name (both need a pax header).
    let paths = root.join("paths");
    write(paths.join("package.json"), br#"{"name":"paths","version":"1.0.0"}"#);
    let at_limit = format!("a/{}.js", "b".repeat(100 - "package/a/".len() - ".js".len()));
    let split = format!("{}/{}.js", ["dir"; 30].join("/"), "c".repeat(60));
    let long_name = format!("d/{}.js", "e".repeat(120));
    let deep = format!("{}/f.js", ["deep"; 40].join("/"));
    for rel in [at_limit.as_str(), split.as_str(), long_name.as_str(), deep.as_str(), "intl/café-ñ.txt"] {
        write(paths.join(rel), format!("{rel}\n").repeat(20).as_bytes());
    }

    // pacote marks a file executable when its path, less the first segment,
    // is a bin target: `cli.js` matches, `bin/run.js` does not.
    let bins = root.join("bins");
    write(bins.join("package.json"), br#"{"name":"bins","version":"1.0.0","bin":{"bins":"./cli.js","run":"bin/run.js"}}"#);
    write(bins.join("cli.js"), b"#!/usr/bin/env node\nconsole.log(1);\n");
    write(bins.join("bin/run.js"), b"#!/usr/bin/env node\nconsole.log(2);\n");
    write(bins.join("tool.sh"), b"#!/bin/sh\necho 3\n");
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(bins.join("tool.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();

    vec![tiny, nested, binary, paths, bins]
}

/// Packs each folder with npm for real and checks the clone's uncompressed
/// tarball byte for byte, then its reported sizes.
#[test]
fn pack_matches_npm() {
    let Some(node) = oracle_node() else { return };
    let npm = node.with_file_name("npm");
    let root = scratch("pack-oracle");
    let out_dir = root.join("out");
    std::fs::create_dir_all(&out_dir).unwrap();
    let mut dirs = synthetic_packages(&root);
    if let Some(extra) = std::env::var_os("PACK_ORACLE_DIRS") {
        dirs.extend(std::env::split_paths(&extra));
    }
    for dir in &dirs {
        let out = Command::new(&node)
            .arg(&npm)
            .args(["pack", "--json", "--ignore-scripts", "--pack-destination"])
            .arg(&out_dir)
            .current_dir(dir)
            .output()
            .expect("npm runs");
        assert!(out.status.success(), "npm pack in {}: {}", dir.display(), String::from_utf8_lossy(&out.stderr));
        let report = super::jsjson::parse(&String::from_utf8(out.stdout).unwrap()).unwrap();
        let want = &report[0];
        let name = want["name"].as_str().unwrap_or_default().to_string();
        let tgz = std::fs::read(out_dir.join(want["filename"].as_str().unwrap())).unwrap();
        // A gzip member with no optional fields: 10-byte header, 8-byte trailer.
        assert_eq!(&tgz[..4], &[0x1f, 0x8b, 8, 0], "{name}: gzip header");
        let npm_tar = crate::zlib::inflate_raw(&tgz[10..tgz.len() - 8], 0).unwrap();

        let pkg = super::jsjson::parse(&std::fs::read_to_string(dir.join("package.json")).unwrap()).unwrap();
        let got = super::pack::npm_pack(dir, &pkg).unwrap();
        let (tar, _) = super::pack::tarball(dir, &pkg, &got.files).unwrap();
        if let Some(at) = tar.iter().zip(&npm_tar).position(|(a, b)| a != b) {
            panic!("{name}: tar differs at byte {at} (block {}, offset {})", at / 512, at % 512);
        }
        assert_eq!(tar.len(), npm_tar.len(), "{name}: tar length");
        assert_eq!(Some(got.size as f64), want["size"].as_f64(), "{name}: size");
        assert_eq!(got.size, tgz.len(), "{name}: tgz length");
        assert_eq!(Some(got.unpacked_size as f64), want["unpackedSize"].as_f64(), "{name}: unpacked size");
        assert_eq!(Some(got.file_count as f64), want["entryCount"].as_f64(), "{name}: entry count");
        eprintln!("pack {name}: {} files, tar and size {} bytes identical", got.file_count, got.size);
    }
    let _ = std::fs::remove_dir_all(&root);
}
