//! Synthesized wooden chess sounds (modal synthesis of a piece hitting a board). Silent if there is no audio device.

use rodio::buffer::SamplesBuffer;
use rodio::{DeviceSinkBuilder, MixerDeviceSink};
use std::cell::Cell;
use std::f32::consts::PI;
use std::num::NonZero;

#[derive(Clone, Copy)]
pub enum Kind {
    Move,
    Capture,
    Check,
    Castle,
    End,
}

const RATE: u32 = 44100;
const VARIANTS: usize = 5;

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
    fn jitter(&mut self, amount: f32) -> f32 {
        1.0 + self.next() * amount
    }
}

fn add(buf: &mut Vec<f32>, at: f32, src: &[f32], gain: f32) {
    let start = (at * RATE as f32) as usize;
    if buf.len() < start + src.len() {
        buf.resize(start + src.len(), 0.0);
    }
    for (i, s) in src.iter().enumerate() {
        buf[start + i] += s * gain;
    }
}

/// One wooden "tok": a few damped resonances of the board and the piece, plus a short filtered click.
fn knock(r: &mut Rng, pitch: f32, hardness: f32, len: f32) -> Vec<f32> {
    let n = (len * RATE as f32) as usize;
    // (frequency, decay per second, amplitude)
    let modes: [(f32, f32, f32); 5] = [
        (170.0 * pitch * r.jitter(0.06), 46.0, 0.55),
        (395.0 * pitch * r.jitter(0.06), 70.0, 0.50),
        (780.0 * pitch * r.jitter(0.08), 105.0, 0.34),
        (1430.0 * pitch * r.jitter(0.08), 150.0, 0.20 * hardness),
        (2650.0 * pitch * r.jitter(0.1), 240.0, 0.12 * hardness),
    ];
    let phases: Vec<f32> = (0..modes.len()).map(|_| r.next().abs() * PI).collect();
    let mut lp = 0.0f32;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / RATE as f32;
        let mut v = 0.0;
        for (k, (f, d, a)) in modes.iter().enumerate() {
            v += (2.0 * PI * f * t + phases[k]).sin() * (-d * t).exp() * a;
        }
        // contact noise: very short, low-passed, gives the "click" of the felt/wood contact
        let noise = r.next();
        lp += (noise - lp) * (0.18 + 0.4 * hardness);
        v += lp * (-900.0 * t).exp() * 0.9 * hardness;
        // soft attack so it never clicks digitally
        let atk = (t / 0.0006).min(1.0);
        out.push(v * atk);
    }
    out
}

fn bell(freq: f32, decay: f32, len: f32) -> Vec<f32> {
    let n = (len * RATE as f32) as usize;
    (0..n)
        .map(|i| {
            let t = i as f32 / RATE as f32;
            ((2.0 * PI * freq * t).sin() + 0.3 * (2.0 * PI * freq * 2.01 * t).sin()) * (-decay * t).exp() * (t / 0.004).min(1.0)
        })
        .collect()
}

fn render(kind: Kind, seed: u32) -> Vec<f32> {
    let mut r = Rng(seed | 1);
    let mut out: Vec<f32> = vec![];
    match kind {
        Kind::Move => {
            let pitch = 1.0 + 0.07 * r.next();
            let k = knock(&mut r, pitch, 0.8, 0.22);
            add(&mut out, 0.0, &k, 0.9);
        }
        Kind::Capture => {
            let a = knock(&mut r, 0.92, 1.0, 0.26);
            add(&mut out, 0.0, &a, 1.0);
            let b = knock(&mut r, 0.78, 0.9, 0.24);
            add(&mut out, 0.017, &b, 0.75);
        }
        Kind::Castle => {
            let a = knock(&mut r, 1.0, 0.8, 0.2);
            add(&mut out, 0.0, &a, 0.85);
            let b = knock(&mut r, 0.9, 0.8, 0.22);
            add(&mut out, 0.115, &b, 0.95);
        }
        Kind::Check => {
            let a = knock(&mut r, 1.05, 1.0, 0.24);
            add(&mut out, 0.0, &a, 0.95);
            add(&mut out, 0.012, &bell(1560.0, 16.0, 0.35), 0.10);
        }
        Kind::End => {
            let a = knock(&mut r, 0.85, 0.9, 0.3);
            add(&mut out, 0.0, &a, 0.9);
            add(&mut out, 0.14, &bell(392.0, 7.0, 0.9), 0.20);
            add(&mut out, 0.30, &bell(523.25, 6.0, 1.0), 0.17);
        }
    }
    let peak = out.iter().fold(0.0f32, |m, s| m.max(s.abs())).max(1e-4);
    for s in out.iter_mut() {
        *s = (*s / peak * 0.85 * 1.15).tanh() * 0.85;
    }
    out
}

pub struct Sound {
    sink: Option<MixerDeviceSink>,
    bank: Vec<Vec<Vec<f32>>>,
    pick: Cell<usize>,
}

fn idx(k: Kind) -> usize {
    match k {
        Kind::Move => 0,
        Kind::Capture => 1,
        Kind::Check => 2,
        Kind::Castle => 3,
        Kind::End => 4,
    }
}

impl Sound {
    pub fn new() -> Sound {
        let sink = DeviceSinkBuilder::open_default_sink().ok();
        let bank = if sink.is_some() {
            [Kind::Move, Kind::Capture, Kind::Check, Kind::Castle, Kind::End]
                .iter()
                .map(|k| (0..VARIANTS).map(|v| render(*k, 0x9e3779b9u32.wrapping_mul(v as u32 + 1 + idx(*k) as u32 * 17))).collect())
                .collect()
        } else {
            vec![]
        };
        Sound { sink, bank, pick: Cell::new(0) }
    }

    pub fn play(&self, kind: Kind, volume: f32) {
        let Some(sink) = &self.sink else { return };
        let Some(variants) = self.bank.get(idx(kind)) else { return };
        // avoid repeating the same variant twice in a row
        let p = (self.pick.get() + 1 + (self.pick.get() * 7 % 3)) % VARIANTS;
        self.pick.set(p);
        let data: Vec<f32> = variants[p].iter().map(|s| s * volume.clamp(0.0, 1.0)).collect();
        let src = SamplesBuffer::new(NonZero::new(1).unwrap(), NonZero::new(RATE).unwrap(), data);
        sink.mixer().add(src);
    }
}

/// Debug helper: write each sound as a 16-bit mono WAV.
pub fn dump(dir: &str) {
    let _ = std::fs::create_dir_all(dir);
    for (name, k) in [("move", Kind::Move), ("capture", Kind::Capture), ("check", Kind::Check), ("castle", Kind::Castle), ("end", Kind::End)] {
        let data = render(k, 0x1234_5679);
        let mut b: Vec<u8> = Vec::new();
        let n = (data.len() * 2) as u32;
        b.extend(b"RIFF");
        b.extend((36 + n).to_le_bytes());
        b.extend(b"WAVEfmt ");
        b.extend(16u32.to_le_bytes());
        b.extend(1u16.to_le_bytes());
        b.extend(1u16.to_le_bytes());
        b.extend(RATE.to_le_bytes());
        b.extend((RATE * 2).to_le_bytes());
        b.extend(2u16.to_le_bytes());
        b.extend(16u16.to_le_bytes());
        b.extend(b"data");
        b.extend(n.to_le_bytes());
        for s in data {
            b.extend(((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
        }
        let _ = std::fs::write(format!("{dir}/{name}.wav"), b);
    }
}
