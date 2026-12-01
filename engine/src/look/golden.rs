//! The look's golden scenes (engine/spec/look/SPEC.md), for every app's check: the scenes as
//! scenes.txt has them, the maps each scene's seed makes, and the pictures as PNG files. An app's
//! check draws each scene with its own shader and writes `<scene>.png`; modules' test compares them
//! with the golden pictures (`LOOK_CHECK=<folder> cargo test --test look_golden`).

use super::rt::{V2, V4};
use std::collections::HashMap;

/// The pictures' size, px each way; the dot sits in the middle.
pub const SIZE: usize = 96;

/// A scene: its name and its values (base's, then its own), each a list of numbers.
pub struct Scene {
    pub name: String,
    pub vals: HashMap<String, Vec<f32>>,
}

impl Scene {
    /// The first number of `key`.
    pub fn f(&self, key: &str) -> f32 {
        self.get(key)[0]
    }
    /// All numbers of `key`, padded with zeros to `n`.
    pub fn n(&self, key: &str, n: usize) -> Vec<f32> {
        let mut v = self.get(key).clone();
        v.resize(n.max(v.len()), 0.0);
        v
    }
    fn get(&self, key: &str) -> &Vec<f32> {
        self.vals
            .get(key)
            .unwrap_or_else(|| panic!("scene {}: no {key}", self.name))
    }
}

/// The scenes in scenes.txt's `text`.
pub fn scenes(text: &str) -> Vec<Scene> {
    let mut base = HashMap::new();
    let mut out = Vec::new();
    for line in text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        let mut words = line.split_whitespace();
        let name = words.next().unwrap_or_default().to_string();
        let mut vals: HashMap<String, Vec<f32>> = if name == "base" {
            HashMap::new()
        } else {
            base.clone()
        };
        for w in words {
            let (k, v) = w
                .split_once('=')
                .unwrap_or_else(|| panic!("{name}: {w} isn't key=value"));
            vals.insert(
                k.to_string(),
                v.split(',').map(|n| n.parse().expect("a number")).collect(),
            );
        }
        if name == "base" {
            base = vals;
        } else {
            out.push(Scene { name, vals });
        }
    }
    out
}

/// The maps' contents, from the seed (SPEC.md): a 32-bit mix of (stream, index, seed).
pub fn hash(k: u32, i: u32, seed: u32) -> u32 {
    let mut x = (k
        .wrapping_mul(7919)
        .wrapping_add(i)
        .wrapping_add(seed.wrapping_mul(104_729)))
    .wrapping_mul(0x9E37_79B9)
        ^ 0x85EB_CA6B;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    x
}

/// A map: w by h texels, rgba bytes.
pub struct Map {
    pub w: usize,
    pub h: usize,
    pub px: Vec<[u8; 4]>,
}

impl Map {
    pub fn texel(&self, x: i64, y: i64) -> V4 {
        let (x, y) = (
            x.clamp(0, self.w as i64 - 1) as usize,
            y.clamp(0, self.h as i64 - 1) as usize,
        );
        let p = self.px[y * self.w + x];
        V4::new(
            p[0] as f32 / 255.0,
            p[1] as f32 / 255.0,
            p[2] as f32 / 255.0,
            p[3] as f32 / 255.0,
        )
    }
    /// Linear between texels, clamped to its edge, texel centres at .5 (as AGSL's eval).
    pub fn eval(&self, g: V2) -> V4 {
        let (x, y) = (g.x - 0.5, g.y - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (tx, ty) = (x - x0, y - y0);
        let (i, j) = (x0 as i64, y0 as i64);
        let lerp = |a: V4, b: V4, t: f32| a * (1.0 - t) + b * t;
        let a = lerp(self.texel(i, j), self.texel(i + 1, j), tx);
        let b = lerp(self.texel(i, j + 1), self.texel(i + 1, j + 1), tx);
        lerp(a, b, ty)
    }
}

/// The scene's maps: the flow, the dye, the height (each cells + 2 a side) and the sparkles (128).
pub fn maps(cells: usize, seed: u32) -> [Map; 4] {
    let n = cells + 2;
    let make = |w: usize, f: &dyn Fn(u32) -> [u8; 4]| Map {
        w,
        h: w,
        px: (0..(w * w) as u32).map(f).collect(),
    };
    let byte = |v: u32, s: u32| ((v >> s) & 0xFF) as u8;
    let liq = make(n, &|i| {
        let v = hash(1, i, seed);
        [byte(v, 16), byte(v, 8), byte(v, 0), 255]
    });
    let ink = make(n, &|i| {
        let a = hash(2, i, seed) >> 24;
        let c = hash(3, i, seed);
        let pm = |s: u32| (((c >> s) & 0xFF) * a / 255) as u8;
        [pm(16), pm(8), pm(0), a as u8]
    });
    let hgt = make(n, &|i| {
        let v = hash(4, i, seed);
        [
            byte(v, 16),
            byte(v, 8),
            (64 + (hash(5, i, seed) & 0x7F)) as u8,
            255,
        ]
    });
    let glint = make(128, &|i| {
        if !hash(6, i, seed).is_multiple_of(5) {
            return [0; 4];
        }
        let v = hash(7, i, seed);
        [byte(v, 16), byte(v, 8), byte(v, 0).max(2), 255]
    });
    [liq, ink, hgt, glint]
}

/// PNG, just enough for these pictures: 8-bit RGBA, no filter, stored (uncompressed) deflate.
pub mod png {
    fn crc(data: &[u8]) -> u32 {
        let mut c = 0xFFFF_FFFFu32;
        for &b in data {
            c ^= b as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    0xEDB8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
            }
        }
        !c
    }

    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend((data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend(data);
        out.extend(&body);
        out.extend(crc(&body).to_be_bytes());
    }

    pub fn encode(w: usize, h: usize, rgba: &[u8]) -> Vec<u8> {
        let mut raw = Vec::new();
        for row in rgba.chunks(w * 4) {
            raw.push(0);
            raw.extend(row);
        }
        let mut z = vec![0x78, 0x01];
        let blocks: Vec<&[u8]> = raw.chunks(65535).collect();
        for (i, b) in blocks.iter().enumerate() {
            z.push((i + 1 == blocks.len()) as u8);
            z.extend((b.len() as u16).to_le_bytes());
            z.extend((!(b.len() as u16)).to_le_bytes());
            z.extend(*b);
        }
        let (mut a, mut b) = (1u32, 0u32);
        for &x in &raw {
            a = (a + x as u32) % 65521;
            b = (b + a) % 65521;
        }
        z.extend(((b << 16) | a).to_be_bytes());
        let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        let mut ihdr = Vec::new();
        ihdr.extend((w as u32).to_be_bytes());
        ihdr.extend((h as u32).to_be_bytes());
        ihdr.extend([8, 6, 0, 0, 0]);
        chunk(&mut out, b"IHDR", &ihdr);
        chunk(&mut out, b"IDAT", &z);
        chunk(&mut out, b"IEND", &[]);
        out
    }

    /// Reads back what encode writes.
    pub fn decode(png: &[u8]) -> Vec<u8> {
        let mut z = Vec::new();
        let mut i = 8;
        let mut w = 0;
        while i + 8 <= png.len() {
            let len = u32::from_be_bytes(png[i..i + 4].try_into().unwrap()) as usize;
            let kind = &png[i + 4..i + 8];
            let data = &png[i + 8..i + 8 + len];
            if kind == b"IHDR" {
                w = u32::from_be_bytes(data[0..4].try_into().unwrap()) as usize;
            } else if kind == b"IDAT" {
                z.extend(data);
            }
            i += 12 + len;
        }
        let mut raw = Vec::new();
        let mut j = 2;
        loop {
            let last = z[j] & 1;
            assert_eq!(z[j] & 6, 0, "only stored blocks");
            let len = u16::from_le_bytes([z[j + 1], z[j + 2]]) as usize;
            raw.extend(&z[j + 5..j + 5 + len]);
            j += 5 + len;
            if last == 1 {
                break;
            }
        }
        raw.chunks(w * 4 + 1)
            .flat_map(|r| r[1..].to_vec())
            .collect()
    }
}
