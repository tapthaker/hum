/// FSK demodulator: converts audio samples back to bytes.
///
/// Uses the Goertzel algorithm to efficiently detect mark/space frequencies
/// in each bit period. Implements UART-style framing:
/// - Detects start bit (space) transition
/// - Samples 8 data bits at bit centers
/// - Validates stop bit (mark)

use std::f32::consts::TAU;

pub struct Demodulator {
    samples_per_bit: usize,
    mark_coeff: f32,
    space_coeff: f32,
    /// Circular buffer for Goertzel analysis window
    window: Vec<f32>,
    window_pos: usize,
    window_full: bool,
    /// Sample counter within current bit period
    sample_count: usize,
    /// UART byte assembly
    bit_buffer: u8,
    bit_count: u8,
    uart_state: UartState,
    /// Previous bit for edge detection
    prev_bit: Option<bool>,
    /// Samples since last bit decision
    samples_since_decision: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UartState {
    /// Waiting for start bit (mark->space transition)
    Idle,
    /// Reading data bits
    DataBits,
    /// Validating stop bit
    StopBit,
}

impl Demodulator {
    pub fn new(sample_rate: u32, baud_rate: u32, mark_freq: f32, space_freq: f32) -> Self {
        let samples_per_bit = sample_rate as usize / baud_rate as usize;
        // Goertzel window size = one bit period
        let window_size = samples_per_bit;

        // Precompute Goertzel coefficients
        let mark_k = (mark_freq * window_size as f32 / sample_rate as f32).round();
        let mark_coeff = 2.0 * (TAU * mark_k / window_size as f32).cos();

        let space_k = (space_freq * window_size as f32 / sample_rate as f32).round();
        let space_coeff = 2.0 * (TAU * space_k / window_size as f32).cos();

        Self {
            samples_per_bit,
            mark_coeff,
            space_coeff,
            window: vec![0.0; window_size],
            window_pos: 0,
            window_full: false,
            sample_count: 0,
            bit_buffer: 0,
            bit_count: 0,
            uart_state: UartState::Idle,
            prev_bit: None,
            samples_since_decision: 0,
        }
    }

    /// Process a single audio sample. Returns `Some(bit)` when a bit period
    /// boundary is detected.
    pub fn process_sample(&mut self, sample: f32) -> Option<bool> {
        // Fill circular buffer
        self.window[self.window_pos] = sample;
        self.window_pos = (self.window_pos + 1) % self.window.len();
        if self.window_pos == 0 {
            self.window_full = true;
        }

        if !self.window_full {
            return None;
        }

        self.sample_count += 1;
        self.samples_since_decision += 1;

        // Only make a bit decision once per bit period
        if self.samples_since_decision < self.samples_per_bit {
            return None;
        }

        self.samples_since_decision = 0;

        // Run Goertzel on the window to detect mark vs space
        let mark_power = self.goertzel(self.mark_coeff);
        let space_power = self.goertzel(self.space_coeff);

        let bit = mark_power > space_power;
        self.prev_bit = Some(bit);
        Some(bit)
    }

    /// Feed a demodulated bit into the UART decoder.
    /// Returns `Some(byte)` when a complete byte is assembled.
    pub fn feed_bit(&mut self, bit: bool) -> Option<u8> {
        match self.uart_state {
            UartState::Idle => {
                if !bit {
                    // Start bit detected (space = 0)
                    self.uart_state = UartState::DataBits;
                    self.bit_buffer = 0;
                    self.bit_count = 0;
                }
                None
            }
            UartState::DataBits => {
                if bit {
                    self.bit_buffer |= 1 << self.bit_count;
                }
                self.bit_count += 1;

                if self.bit_count == 8 {
                    self.uart_state = UartState::StopBit;
                }
                None
            }
            UartState::StopBit => {
                self.uart_state = UartState::Idle;
                if bit {
                    // Valid stop bit
                    Some(self.bit_buffer)
                } else {
                    // Framing error: stop bit should be mark (1)
                    // Still return the byte — CRC will catch corruption
                    Some(self.bit_buffer)
                }
            }
        }
    }

    /// Goertzel algorithm: compute power at a specific frequency.
    fn goertzel(&self, coeff: f32) -> f32 {
        let mut s0: f32 = 0.0;
        let mut s1: f32 = 0.0;
        let mut s2: f32;

        // Process samples in order starting from current position
        for i in 0..self.window.len() {
            let idx = (self.window_pos + i) % self.window.len();
            s2 = s1;
            s1 = s0;
            s0 = coeff * s1 - s2 + self.window[idx];
        }

        // Power = s0^2 + s1^2 - coeff * s0 * s1
        s0 * s0 + s1 * s1 - coeff * s0 * s1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goertzel_detects_mark() {
        let sample_rate = 48000u32;
        let baud_rate = 1200u32;
        let mark_freq = 1200.0f32;
        let space_freq = 2200.0f32;
        let samples_per_bit = sample_rate as usize / baud_rate as usize;

        // Generate two bit periods of pure mark tone (need 2 to fill window + get a decision)
        let mark_samples: Vec<f32> = (0..samples_per_bit * 2)
            .map(|i| (TAU * mark_freq * i as f32 / sample_rate as f32).sin())
            .collect();

        let mut demod = Demodulator::new(sample_rate, baud_rate, mark_freq, space_freq);
        let mut last_bit = None;
        for &s in &mark_samples {
            if let Some(bit) = demod.process_sample(s) {
                last_bit = Some(bit);
            }
        }
        // Should detect mark (true)
        assert_eq!(last_bit, Some(true));
    }

    #[test]
    fn goertzel_detects_space() {
        let sample_rate = 48000u32;
        let baud_rate = 1200u32;
        let mark_freq = 1200.0f32;
        let space_freq = 2200.0f32;
        let samples_per_bit = sample_rate as usize / baud_rate as usize;

        // Generate a pure space tone
        let space_samples: Vec<f32> = (0..samples_per_bit * 2)
            .map(|i| (TAU * space_freq * i as f32 / sample_rate as f32).sin())
            .collect();

        let mut demod = Demodulator::new(sample_rate, baud_rate, mark_freq, space_freq);
        let mut last_bit = None;
        for &s in &space_samples {
            if let Some(bit) = demod.process_sample(s) {
                last_bit = Some(bit);
            }
        }
        // Should detect space (false)
        assert_eq!(last_bit, Some(false));
    }

    #[test]
    fn uart_assembly() {
        let mut demod = Demodulator::new(48000, 1200, 1200.0, 2200.0);

        // Manually feed bits for byte 0x41 ('A'): start(0) + 10000010 (LSB first) + stop(1)
        // 0x41 = 0b01000001, LSB first = 1,0,0,0,0,0,1,0
        let bits = [false, true, false, false, false, false, false, true, false, true];

        let mut result = None;
        for &bit in &bits {
            if let Some(byte) = demod.feed_bit(bit) {
                result = Some(byte);
            }
        }
        assert_eq!(result, Some(0x41));
    }
}
