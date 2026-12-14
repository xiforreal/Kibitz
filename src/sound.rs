//! Tiny synthesized move sounds. Does nothing if there is no audio device.

use rodio::buffer::SamplesBuffer;
use rodio::{DeviceSinkBuilder, MixerDeviceSink};
use std::num::NonZero;

#[derive(Clone, Copy)]
pub enum Kind {
    Move,
    Capture,
    Check,
    Castle,
    End,
}

pub struct Sound {
    sink: Option<MixerDeviceSink>,
}

const RATE: u32 = 44100;

fn render(kind: Kind) -> Vec<f32> {
    let (dur, freq, noise, decay): (f32, f32, f32, f32) = match kind {
        Kind::Move => (0.09, 150.0, 0.55, 38.0),
        Kind::Capture => (0.14, 110.0, 0.9, 26.0),
        Kind::Check => (0.2, 520.0, 0.25, 14.0),
        Kind::Castle => (0.16, 130.0, 0.6, 24.0),
        Kind::End => (0.45, 330.0, 0.0, 6.0),
    };
    let n = (dur * RATE as f32) as usize;
    let mut seed: u32 = 0x1234_5678;
    (0..n)
        .map(|i| {
            let t = i as f32 / RATE as f32;
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let r = ((seed >> 8) as f32 / 8388608.0) - 1.0;
            let env = (-decay * t).exp();
            let tone = (2.0 * std::f32::consts::PI * freq * t).sin();
            (tone * (1.0 - noise) + r * noise) * env * 0.5
        })
        .collect()
}

impl Sound {
    pub fn new() -> Sound {
        Sound { sink: DeviceSinkBuilder::open_default_sink().ok() }
    }

    pub fn play(&self, kind: Kind, volume: f32) {
        let Some(sink) = &self.sink else { return };
        let mut data = render(kind);
        for s in data.iter_mut() {
            *s *= volume.clamp(0.0, 1.0);
        }
        let src = SamplesBuffer::new(NonZero::new(1).unwrap(), NonZero::new(RATE).unwrap(), data);
        sink.mixer().add(src);
    }
}
