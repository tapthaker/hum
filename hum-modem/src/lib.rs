/// FSK audio modem using Bell 202 AFSK modulation.
///
/// - Mark frequency (bit 1): 1200 Hz
/// - Space frequency (bit 0): 2200 Hz
/// - Baud rate: 1200 baud (default), upgradeable to 9600
/// - Modulation: continuous-phase sine wave
/// - Demodulation: Goertzel algorithm (efficient single-frequency DFT)
/// - Audio I/O: CPAL (ALSA on Linux, CoreAudio on macOS)

mod modulator;
mod demodulator;

pub use modulator::Modulator;
pub use demodulator::Demodulator;

use std::sync::mpsc;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

/// Bell 202 mark frequency (bit 1)
pub const MARK_FREQ: f32 = 1200.0;
/// Bell 202 space frequency (bit 0)
pub const SPACE_FREQ: f32 = 2200.0;
/// Default baud rate
pub const DEFAULT_BAUD: u32 = 1200;
/// Default sample rate
pub const DEFAULT_SAMPLE_RATE: u32 = 48000;

/// Modem configuration
#[derive(Debug, Clone)]
pub struct ModemConfig {
    pub baud_rate: u32,
    pub sample_rate: u32,
    pub mark_freq: f32,
    pub space_freq: f32,
}

impl Default for ModemConfig {
    fn default() -> Self {
        Self {
            baud_rate: DEFAULT_BAUD,
            sample_rate: DEFAULT_SAMPLE_RATE,
            mark_freq: MARK_FREQ,
            space_freq: SPACE_FREQ,
        }
    }
}

/// Transmit framed data over audio output.
///
/// Encodes `payload` into a frame, modulates it to FSK audio, and plays
/// it through the default audio output device (or the specified device).
pub fn transmit(
    payload: &[u8],
    config: &ModemConfig,
    device_name: Option<&str>,
) -> anyhow::Result<()> {
    // Frame the payload
    let mut frame_buf = [0u8; 300]; // max frame
    let frame_len = hum_proto::encode(payload, &mut frame_buf);
    let frame = &frame_buf[..frame_len];

    // Modulate to audio samples
    let mut modulator = Modulator::new(config.sample_rate, config.baud_rate, config.mark_freq, config.space_freq);
    let samples = modulator.modulate(frame);

    // Add a short silence at the end for the audio device to flush
    let silence_samples = (config.sample_rate as usize) / 10; // 100ms
    let mut all_samples = samples;
    all_samples.extend(std::iter::repeat(0.0f32).take(silence_samples));

    // Play through CPAL
    let host = cpal::default_host();
    let device = match device_name {
        Some(name) => host
            .output_devices()?
            .find(|d| d.name().map(|n| n.contains(name)).unwrap_or(false))
            .ok_or_else(|| anyhow::anyhow!("output device '{}' not found", name))?,
        None => host.default_output_device()
            .ok_or_else(|| anyhow::anyhow!("no default output device"))?,
    };

    let stream_config = cpal::StreamConfig {
        channels: 1,
        sample_rate: cpal::SampleRate(config.sample_rate),
        buffer_size: cpal::BufferSize::Default,
    };

    let (done_tx, done_rx) = mpsc::sync_channel::<()>(1);
    let mut sample_idx = 0;
    let total_samples = all_samples.len();

    let stream = device.build_output_stream(
        &stream_config,
        move |output: &mut [f32], _: &cpal::OutputCallbackInfo| {
            for sample in output.iter_mut() {
                if sample_idx < total_samples {
                    *sample = all_samples[sample_idx];
                    sample_idx += 1;
                } else {
                    *sample = 0.0;
                }
            }
            if sample_idx >= total_samples {
                let _ = done_tx.try_send(());
            }
        },
        |err| eprintln!("audio output error: {}", err),
        None,
    )?;

    stream.play()?;
    done_rx.recv()?;

    // Small delay to let the audio buffer drain
    std::thread::sleep(std::time::Duration::from_millis(200));

    drop(stream);
    Ok(())
}

/// Receive framed data from audio input.
///
/// Listens on the default audio input device (or specified device), demodulates
/// FSK audio, decodes frames, and returns the first complete payload received.
/// Times out after `timeout` duration.
pub fn receive(
    config: &ModemConfig,
    device_name: Option<&str>,
    timeout: std::time::Duration,
) -> anyhow::Result<Vec<u8>> {
    let host = cpal::default_host();
    let device = match device_name {
        Some(name) => host
            .input_devices()?
            .find(|d| d.name().map(|n| n.contains(name)).unwrap_or(false))
            .ok_or_else(|| anyhow::anyhow!("input device '{}' not found", name))?,
        None => host.default_input_device()
            .ok_or_else(|| anyhow::anyhow!("no default input device"))?,
    };

    let stream_config = cpal::StreamConfig {
        channels: 1,
        sample_rate: cpal::SampleRate(config.sample_rate),
        buffer_size: cpal::BufferSize::Default,
    };

    let (payload_tx, payload_rx) = mpsc::sync_channel::<Vec<u8>>(1);
    let sample_rate = config.sample_rate;
    let baud_rate = config.baud_rate;
    let mark_freq = config.mark_freq;
    let space_freq = config.space_freq;

    let stream = device.build_input_stream(
        &stream_config,
        move |data: &[f32], _: &cpal::InputCallbackInfo| {
            // We use a thread-local demodulator to avoid Send requirement
            thread_local! {
                static DEMOD: std::cell::RefCell<Option<(Demodulator, hum_proto::Decoder)>> = const { std::cell::RefCell::new(None) };
            }

            DEMOD.with(|cell| {
                let mut opt = cell.borrow_mut();
                let (demod, decoder) = opt.get_or_insert_with(|| {
                    (
                        Demodulator::new(sample_rate, baud_rate, mark_freq, space_freq),
                        hum_proto::Decoder::new(),
                    )
                });

                for &sample in data {
                    if let Some(bit) = demod.process_sample(sample) {
                        let byte_opt = demod.feed_bit(bit);
                        if let Some(byte) = byte_opt {
                            if let Some(payload) = decoder.feed(byte) {
                                let _ = payload_tx.try_send(payload.to_vec());
                            }
                        }
                    }
                }
            });
        },
        |err| eprintln!("audio input error: {}", err),
        None,
    )?;

    stream.play()?;

    match payload_rx.recv_timeout(timeout) {
        Ok(payload) => {
            drop(stream);
            Ok(payload)
        }
        Err(_) => {
            drop(stream);
            Err(anyhow::anyhow!("receive timeout"))
        }
    }
}

/// List available audio devices.
pub fn list_devices() -> anyhow::Result<()> {
    let host = cpal::default_host();

    println!("Output devices:");
    for device in host.output_devices()? {
        if let Ok(name) = device.name() {
            let is_default = host.default_output_device()
                .and_then(|d| d.name().ok())
                .map(|n| n == name)
                .unwrap_or(false);
            println!("  {} {}", name, if is_default { "(default)" } else { "" });
        }
    }

    println!("\nInput devices:");
    for device in host.input_devices()? {
        if let Ok(name) = device.name() {
            let is_default = host.default_input_device()
                .and_then(|d| d.name().ok())
                .map(|n| n == name)
                .unwrap_or(false);
            println!("  {} {}", name, if is_default { "(default)" } else { "" });
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_modulate_demodulate() {
        let config = ModemConfig::default();
        let payload = b"Hello";

        // Frame it
        let mut frame_buf = [0u8; 64];
        let frame_len = hum_proto::encode(payload, &mut frame_buf);
        let frame = &frame_buf[..frame_len];

        // Modulate
        let mut modulator = Modulator::new(
            config.sample_rate, config.baud_rate,
            config.mark_freq, config.space_freq,
        );
        let samples = modulator.modulate(frame);

        // Demodulate
        let mut demodulator = Demodulator::new(
            config.sample_rate, config.baud_rate,
            config.mark_freq, config.space_freq,
        );
        let mut decoder = hum_proto::Decoder::new();
        let mut result = None;

        for &sample in &samples {
            if let Some(bit) = demodulator.process_sample(sample) {
                if let Some(byte) = demodulator.feed_bit(bit) {
                    if let Some(data) = decoder.feed(byte) {
                        result = Some(data.to_vec());
                        break;
                    }
                }
            }
        }

        assert_eq!(result.unwrap(), payload);
    }

    #[test]
    fn loopback_with_noise() {
        let config = ModemConfig::default();
        let payload = b"Noisy";

        let mut frame_buf = [0u8; 64];
        let frame_len = hum_proto::encode(payload, &mut frame_buf);
        let frame = &frame_buf[..frame_len];

        let mut modulator = Modulator::new(
            config.sample_rate, config.baud_rate,
            config.mark_freq, config.space_freq,
        );
        let samples = modulator.modulate(frame);

        // Add moderate noise
        let noisy_samples: Vec<f32> = samples.iter().enumerate().map(|(i, &s)| {
            let noise = ((i as f32 * 7.3).sin() * 0.05) + ((i as f32 * 13.7).sin() * 0.03);
            s + noise
        }).collect();

        let mut demodulator = Demodulator::new(
            config.sample_rate, config.baud_rate,
            config.mark_freq, config.space_freq,
        );
        let mut decoder = hum_proto::Decoder::new();
        let mut result = None;

        for &sample in &noisy_samples {
            if let Some(bit) = demodulator.process_sample(sample) {
                if let Some(byte) = demodulator.feed_bit(bit) {
                    if let Some(data) = decoder.feed(byte) {
                        result = Some(data.to_vec());
                        break;
                    }
                }
            }
        }

        assert_eq!(result.unwrap(), payload);
    }
}
