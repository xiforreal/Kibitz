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

struct Clip {
    rate: u32,
    data: Vec<f32>, // mono
}

fn decode<R: std::io::Read + std::io::Seek + Send + Sync + 'static>(r: R) -> Option<Clip> {
    use rodio::Source;
    let dec = rodio::Decoder::new(r).ok()?;
    let ch = dec.channels().get() as usize;
    let rate = dec.sample_rate().get();
    let all: Vec<f32> = dec.collect();
    if all.is_empty() {
        return None;
    }
    let data = all.chunks(ch.max(1)).map(|c| c.iter().sum::<f32>() / c.len() as f32).collect();
    Some(Clip { rate, data })
}

fn mix_at(base: &Clip, extra: &[f32], at: f32, gain: f32) -> Clip {
    let mut data = base.data.clone();
    let start = (at * base.rate as f32) as usize;
    if data.len() < start + extra.len() {
        data.resize(start + extra.len(), 0.0);
    }
    for (i, s) in extra.iter().enumerate() {
        data[start + i] += s * gain;
    }
    Clip { rate: base.rate, data }
}

fn tone(rate: u32, freq: f32, decay: f32, len: f32) -> Vec<f32> {
    let n = (len * rate as f32) as usize;
    (0..n)
        .map(|i| {
            let t = i as f32 / rate as f32;
            ((2.0 * PI * freq * t).sin() + 0.3 * (2.0 * PI * freq * 2.01 * t).sin()) * (-decay * t).exp() * (t / 0.004).min(1.0)
        })
        .collect()
}

fn from_synth(kind: Kind) -> Clip {
    Clip { rate: RATE, data: render(kind, 0x1234_5679) }
}

/// ~/.config/kibitz/sounds/<name>.(ogg|mp3|wav|flac) overrides the built-in sound.
fn custom(name: &str) -> Option<Clip> {
    let dir = dirs::config_dir()?.join("kibitz").join("sounds");
    for ext in ["ogg", "mp3", "wav", "flac"] {
        let p = dir.join(format!("{name}.{ext}"));
        if let Ok(f) = std::fs::File::open(&p) {
            if let Some(c) = decode(std::io::BufReader::new(f)) {
                return Some(c);
            }
        }
    }
    None
}

pub struct Sound {
    sink: Option<MixerDeviceSink>,
    clips: Vec<Clip>,
    pick: Cell<u32>,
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
        let clips = if sink.is_some() { build_clips() } else { vec![] };
        Sound { sink, clips, pick: Cell::new(0x2545_f491) }
    }

    fn _unused(&self) {}
}

fn build_clips() -> Vec<Clip> {
    {
        {
            let mv = decode(std::io::Cursor::new(include_bytes!("../assets/sounds/Move.ogg").as_slice())).unwrap_or_else(|| from_synth(Kind::Move));
            let cap = decode(std::io::Cursor::new(include_bytes!("../assets/sounds/Capture.ogg").as_slice())).unwrap_or_else(|| from_synth(Kind::Capture));
            let check = mix_at(&mv, &tone(mv.rate, 1480.0, 20.0, 0.3), 0.006, 0.07);
            let castle = mix_at(&mv, &mv.data, 0.115, 0.9);
            let mut end = mix_at(&cap, &tone(cap.rate, 392.0, 7.0, 0.9), 0.14, 0.16);
            end = mix_at(&end, &tone(cap.rate, 523.25, 6.0, 1.0), 0.30, 0.13);
            let mut clips = vec![mv, cap, check, castle, end];
            for (i, name) in ["move", "capture", "check", "castle", "end"].iter().enumerate() {
                if let Some(c) = custom(name) {
                    clips[i] = c;
                }
            }
            for c in clips.iter_mut() {
                let pk = c.data.iter().fold(0.0f32, |m, x| m.max(x.abs()));
                if pk > 0.9 {
                    for x in c.data.iter_mut() {
                        *x *= 0.9 / pk;
                    }
                }
            }
            return clips;
        }
    }
}

impl Sound {
    pub fn play(&self, kind: Kind, volume: f32) {
        use rodio::Source;
        let Some(sink) = &self.sink else { return };
        let Some(c) = self.clips.get(idx(kind)) else { return };
        // tiny pitch variation so repeated moves don't sound mechanical
        let mut x = self.pick.get();
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.pick.set(x);
        let speed = 0.97 + (x % 1000) as f32 / 1000.0 * 0.06;
        let v = volume.clamp(0.0, 1.0);
        let data: Vec<f32> = c.data.iter().map(|s| s * v).collect();
        let src = SamplesBuffer::new(NonZero::new(1).unwrap(), NonZero::new(c.rate).unwrap(), data);
        sink.mixer().add(src.speed(speed));
    }
}

/// Debug helper: write each sound as a 16-bit mono WAV.
pub fn dump(dir: &str) {
    let _ = std::fs::create_dir_all(dir);
    let clips = build_clips();
    for (name, k) in [("move", Kind::Move), ("capture", Kind::Capture), ("check", Kind::Check), ("castle", Kind::Castle), ("end", Kind::End)] {
        let data = clips[idx(k)].data.clone();
        let rate = clips[idx(k)].rate;
        let mut b: Vec<u8> = Vec::new();
        let n = (data.len() * 2) as u32;
        b.extend(b"RIFF");
        b.extend((36 + n).to_le_bytes());
        b.extend(b"WAVEfmt ");
        b.extend(16u32.to_le_bytes());
        b.extend(1u16.to_le_bytes());
        b.extend(1u16.to_le_bytes());
        b.extend(rate.to_le_bytes());
        b.extend((rate * 2).to_le_bytes());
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
