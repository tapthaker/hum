/// FSK modulator: converts bytes to continuous-phase audio samples.
///
/// Uses Bell 202 AFSK encoding:
/// - Each byte is transmitted as: 1 start bit (space) + 8 data bits (LSB first) + 1 stop bit (mark)
/// - Mark (1) = mark_freq Hz, Space (0) = space_freq Hz
/// - Continuous phase between frequency transitions to avoid clicks

use std::f32::consts::TAU;

pub struct Modulator {
    sample_rate: u32,
    samples_per_bit: usize,
    mark_freq: f32,
    space_freq: f32,
    phase: f32,
}

impl Modulator {
    pub fn new(sample_rate: u32, baud_rate: u32, mark_freq: f32, space_freq: f32) -> Self {
        Self {
            sample_rate,
            samples_per_bit: sample_rate as usize / baud_rate as usize,
            mark_freq,
            space_freq,
            phase: 0.0,
        }
    }

    /// Modulate a byte slice into audio samples.
    /// Returns a Vec of f32 samples in [-1.0, 1.0].
    pub fn modulate(&mut self, data: &[u8]) -> Vec<f32> {
        let bits_per_byte = 10; // start + 8 data + stop
        let mut samples = Vec::with_capacity(data.len() * bits_per_byte * self.samples_per_bit);

        // Leading carrier: a few mark bits for receiver to sync
        for _ in 0..4 {
            self.generate_bit(true, &mut samples);
        }

        for &byte in data {
            // Start bit (space = 0)
            self.generate_bit(false, &mut samples);

            // Data bits, LSB first
            for i in 0..8 {
                let bit = (byte >> i) & 1 == 1;
                self.generate_bit(bit, &mut samples);
            }

            // Stop bit (mark = 1)
            self.generate_bit(true, &mut samples);
        }

        // Trailing carrier
        for _ in 0..4 {
            self.generate_bit(true, &mut samples);
        }

        samples
    }

    /// Generate audio samples for a single bit period.
    fn generate_bit(&mut self, mark: bool, output: &mut Vec<f32>) {
        let freq = if mark { self.mark_freq } else { self.space_freq };
        let phase_increment = TAU * freq / self.sample_rate as f32;

        for _ in 0..self.samples_per_bit {
            output.push(self.phase.sin() * 0.8); // 80% amplitude to avoid clipping
            self.phase += phase_increment;
            if self.phase >= TAU {
                self.phase -= TAU;
            }
        }
    }
}
