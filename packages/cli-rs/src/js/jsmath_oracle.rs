//! Checks the `jsmath` ports bit for bit against `jsmath_oracle.txt`, which
//! scripts/jsmath-oracle.mjs records from the reference Node. Both sides draw
//! the same inputs from SplitMix64 with a fixed seed, so the file holds only
//! hashes of the results and a few samples. The generator below must stay in
//! step with the script's generator.
//!
//! `pow` depends on the host's C library, so the file leaves it out. With
//! NODE_ORACLE set to the reference Node binary, a test runs the script on
//! this machine and checks `pow` against its output.

use super::jsmath;
use std::f64::consts::PI;

const ORACLE: &str = include_str!("jsmath_oracle.txt");
const SEED: u64 = 0x6a736d6174680001;
const FNV_OFFSET: u64 = 0xcbf29ce484222325;
const NAN_BITS: u64 = 0x7ff8000000000000;
const MANTISSA: u64 = (1 << 52) - 1;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 * 2f64.powi(-53)
    }
    fn sign(&mut self) -> u64 {
        (self.next() & 1) << 63
    }
    fn with_exponent(&mut self, sign: u64, exponent: u64) -> f64 {
        f64::from_bits(sign | (exponent << 52) | (self.next() & MANTISSA))
    }
}

fn specials() -> Vec<f64> {
    let p = |e: i32| 2f64.powi(e);
    vec![
        0.0, -0.0, f64::INFINITY, f64::NEG_INFINITY, f64::NAN, 1.0, -1.0, 0.5, -0.5, 2.0, -2.0, 3.0, -3.0, 10.0, 0.1,
        f64::from_bits(1), -f64::from_bits(1), f64::MAX, -f64::MAX,
        p(-1022), -p(-1022), 1.0 - p(-53), 1.0 + p(-52), -1.0 + p(-53), -1.0 - p(-52),
        PI, -PI, PI / 2.0, -PI / 2.0, PI / 4.0, std::f64::consts::E, std::f64::consts::LN_2,
        709.782712893384, -745.1332191019411, p(31), p(52), p(53), p(1023),
    ]
}

fn pow_exponents() -> Vec<f64> {
    let p = |e: i32| 2f64.powi(e);
    vec![
        0.0, -0.0, 1.0, -1.0, 2.0, -2.0, 3.0, -3.0, 0.5, -0.5, 0.25, 1.0 / 3.0, 2.4, 1.0 / 2.4, 1075.0, -1075.0,
        1e10, -1e10, p(53), p(53) + 2.0, p(63), -p(63), p(64), p(-65), p(-70),
        f64::INFINITY, f64::NEG_INFINITY, f64::NAN, f64::MAX, f64::from_bits(1),
    ]
}

/// One input for a one-argument function.
fn value(r: &mut Rng) -> f64 {
    match r.below(16) {
        0..=3 => f64::from_bits(r.next()),
        4 => f64::from_bits(r.sign() | (r.next() & MANTISSA)),
        5 => {
            let s = specials();
            s[r.below(s.len() as u64) as usize]
        }
        6 => {
            // Near a multiple of pi/2.
            let m = 1 + r.below(60);
            let k = (r.next() >> (64 - m)) as f64;
            let near = (k * PI) / 2.0;
            let bits = (near.to_bits() as i64 + r.below(9) as i64 - 4) as u64;
            let x = if near == 0.0 { f64::from_bits(r.below(5)) } else { f64::from_bits(bits) };
            if r.below(2) == 0 { x } else { -x }
        }
        7 => {
            let sign = r.sign();
            let exponent = 1000 + r.below(1047);
            r.with_exponent(sign, exponent)
        }
        8 => {
            let sign = r.sign();
            let exponent = 1 + r.below(60);
            r.with_exponent(sign, exponent)
        }
        9..=11 => {
            let a = 2f64.powi(r.below(12) as i32 - 4);
            (2.0 * r.unit() - 1.0) * a
        }
        12 | 13 => {
            let sign = r.sign();
            let exponent = 1023 - 40 + r.below(81);
            r.with_exponent(sign, exponent)
        }
        14 => {
            let u = r.unit();
            1.0 + (u - 0.5) * 2f64.powi(-(r.below(50) as i32))
        }
        _ => (r.below(200) as f64 - 100.0) / 2.0,
    }
}

/// One exponent for `Math.pow`.
fn exponent(r: &mut Rng) -> f64 {
    match r.below(4) {
        0 => value(r),
        1 => {
            if r.below(2) == 0 {
                r.below(2001) as f64 - 1000.0
            } else {
                let bits = r.next();
                (bits >> r.below(64)) as f64
            }
        }
        2 => {
            let e = pow_exponents();
            e[r.below(e.len() as u64) as usize]
        }
        _ => {
            let int = r.below(201) as f64 - 100.0;
            let u = r.unit();
            int + (u - 0.5) * 2f64.powi(-(r.below(40) as i32))
        }
    }
}

type Case = (fn(&mut Rng) -> Vec<f64>, fn(&[f64]) -> f64);

fn one(r: &mut Rng) -> Vec<f64> {
    vec![value(r)]
}

fn functions() -> Vec<(&'static str, Case)> {
    vec![
        ("pow", (|r| vec![value(r), exponent(r)], |a| jsmath::pow(a[0], a[1]))),
        ("cbrt", (one, |a| jsmath::cbrt(a[0]))),
        ("atan2", (|r| vec![value(r), value(r)], |a| jsmath::atan2(a[0], a[1]))),
        ("atan", (one, |a| jsmath::atan(a[0]))),
        ("sin", (one, |a| jsmath::sin(a[0]))),
        ("cos", (one, |a| jsmath::cos(a[0]))),
        ("hypot", (|r| (0..1 + r.below(4)).map(|_| value(r)).collect(), jsmath::hypot)),
        ("exp", (one, |a| jsmath::exp(a[0]))),
        ("expm1", (one, |a| jsmath::expm1(a[0]))),
        ("log", (one, |a| jsmath::log(a[0]))),
        ("log1p", (one, |a| jsmath::log1p(a[0]))),
        ("log2", (one, |a| jsmath::log2(a[0]))),
        ("log10", (one, |a| jsmath::log10(a[0]))),
    ]
}

fn canon(x: f64) -> u64 {
    if x.is_nan() { NAN_BITS } else { x.to_bits() }
}

fn mix(h: u64, bits: u64) -> u64 {
    (h ^ bits).wrapping_mul(0x100000001b3)
}

fn hex(bits: &[u64]) -> String {
    bits.iter().map(|b| format!("{b:016x}")).collect::<Vec<_>>().join(",")
}

/// Checks each function that `oracle` lists; returns how many results match.
fn check(oracle: &str) -> usize {
    let header = oracle.lines().find_map(|l| l.strip_prefix("# count ")).expect("count line");
    let nums: Vec<usize> = header.split(" chunk ").map(|n| n.parse().unwrap()).collect();
    let (count, chunk) = (nums[0], nums[1]);
    let mut failures = vec![];
    let mut passed = 0;
    for (index, (name, (draw, f))) in functions().into_iter().enumerate() {
        let Some(line) = oracle.lines().find(|l| l.split(' ').next() == Some(name)) else { continue };
        let hashes: Vec<&str> = line.split(' ').skip(1).collect();
        let samples: Vec<(usize, &str, &str)> = oracle
            .lines()
            .filter_map(|l| l.strip_prefix("sample ")?.strip_prefix(name)?.strip_prefix(' '))
            .map(|l| {
                let p: Vec<&str> = l.split(' ').collect();
                (p[0].parse().unwrap(), p[1], p[2])
            })
            .collect();
        let mut r = Rng(SEED ^ ((index as u64 + 1) << 56));
        let (mut all, mut part) = (FNV_OFFSET, FNV_OFFSET);
        let mut bad_chunks = vec![];
        let mut bad_samples = vec![];
        for i in 0..count {
            let args = draw(&mut r);
            let bits = canon(f(&args));
            all = mix(all, bits);
            part = mix(part, bits);
            if (i + 1) % chunk == 0 {
                if format!("{part:016x}") != hashes[1 + i / chunk] {
                    bad_chunks.push(i / chunk);
                }
                part = FNV_OFFSET;
            }
            if let Some((_, want_args, want)) = samples.iter().find(|s| s.0 == i) {
                let got_args = hex(&args.iter().map(|a| canon(*a)).collect::<Vec<_>>());
                assert_eq!(&got_args, want_args, "{name} input {i}: the generator no longer matches the recorder");
                if format!("{bits:016x}") != *want {
                    bad_samples.push(format!("{name}({got_args}) = {bits:016x}, Node {want}"));
                }
            }
        }
        if format!("{all:016x}") == hashes[0] {
            passed += count;
        } else {
            failures.push(format!("{name}: chunks {bad_chunks:?} differ; samples: {bad_samples:?}"));
        }
    }
    assert!(failures.is_empty(), "results differ from the reference Node (dump a chunk with scripts/jsmath-oracle.mjs --dump):\n{}", failures.join("\n"));
    passed
}

#[test]
fn jsmath_matches_recorded_node_bit_for_bit() {
    let passed = check(ORACLE);
    assert_eq!(passed, 12 * 131072, "every function but pow is in the oracle");
    eprintln!("jsmath oracle: {passed} results match");
}

#[test]
fn jsmath_pow_matches_node_on_this_machine() {
    let Ok(node) = std::env::var("NODE_ORACLE") else {
        eprintln!("NODE_ORACLE is not set; pow is not compared");
        return;
    };
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/jsmath-oracle.mjs");
    let out = std::process::Command::new(node).args([script, "--only", "pow"]).output().expect("run the reference Node");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let passed = check(&String::from_utf8(out.stdout).unwrap());
    assert_eq!(passed, 131072);
    eprintln!("jsmath pow: {passed} results match");
}

#[test]
fn pow_applies_v8_cases_before_the_c_library() {
    let bits = |x: f64| x.to_bits();
    for x in [1.0, -1.0] {
        assert!(jsmath::pow(x, f64::INFINITY).is_nan());
        assert!(jsmath::pow(x, f64::NEG_INFINITY).is_nan());
    }
    assert!(jsmath::pow(1.0, f64::NAN).is_nan());
    assert!(jsmath::pow(f64::NAN, 0.5).is_nan());
    assert_eq!(jsmath::pow(f64::NAN, 0.0), 1.0);
    assert_eq!(jsmath::pow(f64::NAN, -0.0), 1.0);
    assert_eq!(bits(jsmath::pow(-0.0, 0.5)), bits(0.0));
    assert_eq!(jsmath::pow(f64::NEG_INFINITY, 0.5), f64::INFINITY);
    assert_eq!(jsmath::pow(f64::INFINITY, 0.5), f64::INFINITY);
    assert_eq!(bits(jsmath::pow(-0.0, 2.0)), bits(0.0));
    let x = 1.0000000000000002;
    assert_eq!(bits(jsmath::pow(x, 2.0)), bits(x * x));
    assert_eq!(bits(jsmath::pow(2.0, 0.5)), bits(2f64.sqrt()));
    assert!(jsmath::pow(-8.0, 1.0 / 3.0).is_nan());
}
