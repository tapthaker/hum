/// Binary framing protocol for audio modem transmission.
///
/// Frame format:
///   [PREAMBLE: 0xAA x 8] [SYNC: 0x7E] [LEN: 1 byte] [PAYLOAD: 1-255 bytes] [CRC16: 2 bytes]
///
/// - Preamble: 8 bytes of 0xAA (alternating bits for clock recovery)
/// - Sync: 0x7E marks start of frame data
/// - Length: payload length (1-255)
/// - Payload: the actual data
/// - CRC: CRC-16-CCITT over LEN + PAYLOAD

use crc::{Crc, CRC_16_IBM_SDLC};

const PREAMBLE_BYTE: u8 = 0xAA;
const PREAMBLE_LEN: usize = 8;
const SYNC_BYTE: u8 = 0x7E;
const CRC: Crc<u16> = Crc::<u16>::new(&CRC_16_IBM_SDLC);

/// Maximum payload size per frame.
pub const MAX_PAYLOAD: usize = 255;

/// Encode a payload into a frame. Returns the number of bytes written.
/// Buffer must be at least `frame_size(payload.len())` bytes.
pub fn encode(payload: &[u8], buf: &mut [u8]) -> usize {
    assert!(!payload.is_empty() && payload.len() <= MAX_PAYLOAD);
    let total = frame_size(payload.len());
    assert!(buf.len() >= total);

    // Preamble
    buf[..PREAMBLE_LEN].fill(PREAMBLE_BYTE);
    // Sync
    buf[PREAMBLE_LEN] = SYNC_BYTE;
    // Length
    buf[PREAMBLE_LEN + 1] = payload.len() as u8;
    // Payload
    let payload_start = PREAMBLE_LEN + 2;
    buf[payload_start..payload_start + payload.len()].copy_from_slice(payload);
    // CRC over LEN + PAYLOAD
    let crc_data = &buf[PREAMBLE_LEN + 1..payload_start + payload.len()];
    let crc_val = CRC.checksum(crc_data);
    let crc_start = payload_start + payload.len();
    buf[crc_start..crc_start + 2].copy_from_slice(&crc_val.to_le_bytes());

    total
}

/// Returns the total frame size for a given payload length.
pub fn frame_size(payload_len: usize) -> usize {
    PREAMBLE_LEN + 1 + 1 + payload_len + 2 // preamble + sync + len + payload + crc
}

/// Streaming frame decoder state machine.
#[derive(Debug)]
pub struct Decoder {
    state: DecoderState,
    preamble_count: usize,
    payload_len: u8,
    buf: [u8; MAX_PAYLOAD + 1], // +1 for LEN byte
    buf_pos: usize,
    crc_buf: [u8; 2],
    crc_pos: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DecoderState {
    /// Waiting for preamble bytes (0xAA)
    WaitPreamble,
    /// Got enough preamble, waiting for sync (0x7E)
    WaitSync,
    /// Reading length byte
    ReadLen,
    /// Reading payload bytes
    ReadPayload,
    /// Reading CRC bytes
    ReadCrc,
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    pub fn new() -> Self {
        Self {
            state: DecoderState::WaitPreamble,
            preamble_count: 0,
            payload_len: 0,
            buf: [0; MAX_PAYLOAD + 1],
            buf_pos: 0,
            crc_buf: [0; 2],
            crc_pos: 0,
        }
    }

    /// Reset decoder state (e.g., after an error).
    pub fn reset(&mut self) {
        self.state = DecoderState::WaitPreamble;
        self.preamble_count = 0;
        self.buf_pos = 0;
        self.crc_pos = 0;
    }

    /// Feed one byte into the decoder. Returns `Some(payload)` when a
    /// complete, CRC-valid frame is decoded.
    pub fn feed(&mut self, byte: u8) -> Option<&[u8]> {
        match self.state {
            DecoderState::WaitPreamble => {
                if byte == PREAMBLE_BYTE {
                    self.preamble_count += 1;
                    if self.preamble_count >= 4 {
                        self.state = DecoderState::WaitSync;
                    }
                } else if byte == SYNC_BYTE && self.preamble_count >= 4 {
                    // Preamble followed directly by sync
                    self.state = DecoderState::ReadLen;
                } else {
                    self.preamble_count = 0;
                }
                None
            }
            DecoderState::WaitSync => {
                if byte == PREAMBLE_BYTE {
                    // More preamble bytes, keep waiting
                    self.preamble_count += 1;
                } else if byte == SYNC_BYTE {
                    self.state = DecoderState::ReadLen;
                } else {
                    // Invalid byte, reset
                    self.reset();
                }
                None
            }
            DecoderState::ReadLen => {
                if byte == 0 {
                    // Zero-length payload is invalid
                    self.reset();
                    return None;
                }
                self.payload_len = byte;
                self.buf[0] = byte; // Store LEN for CRC
                self.buf_pos = 1;
                self.state = DecoderState::ReadPayload;
                None
            }
            DecoderState::ReadPayload => {
                self.buf[self.buf_pos] = byte;
                self.buf_pos += 1;
                if self.buf_pos == 1 + self.payload_len as usize {
                    self.state = DecoderState::ReadCrc;
                    self.crc_pos = 0;
                }
                None
            }
            DecoderState::ReadCrc => {
                self.crc_buf[self.crc_pos] = byte;
                self.crc_pos += 1;
                if self.crc_pos == 2 {
                    let received_crc = u16::from_le_bytes(self.crc_buf);
                    let crc_data = &self.buf[..1 + self.payload_len as usize];
                    let computed_crc = CRC.checksum(crc_data);

                    if received_crc == computed_crc {
                        // Reset state for next frame
                        let payload_len = self.payload_len as usize;
                        self.state = DecoderState::WaitPreamble;
                        self.preamble_count = 0;
                        self.crc_pos = 0;
                        // Return payload (buf[1..1+payload_len])
                        Some(&self.buf[1..1 + payload_len])
                    } else {
                        // CRC mismatch, discard frame
                        self.reset();
                        None
                    }
                } else {
                    None
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_decode_roundtrip() {
        let payload = b"Hello";
        let mut frame = [0u8; 64];
        let n = encode(payload, &mut frame);

        let mut decoder = Decoder::new();
        let mut result = None;
        for &byte in &frame[..n] {
            if let Some(data) = decoder.feed(byte) {
                result = Some(data.to_vec());
                break;
            }
        }
        assert_eq!(result.unwrap(), payload);
    }

    #[test]
    fn decode_rejects_bad_crc() {
        let payload = b"Test";
        let mut frame = [0u8; 64];
        let n = encode(payload, &mut frame);

        // Corrupt CRC
        frame[n - 1] ^= 0xFF;

        let mut decoder = Decoder::new();
        let mut result = None;
        for &byte in &frame[..n] {
            if let Some(data) = decoder.feed(byte) {
                result = Some(data.to_vec());
                break;
            }
        }
        assert!(result.is_none());
    }

    #[test]
    fn decode_multiple_frames() {
        let mut frame_buf = [0u8; 128];
        let mut pos = 0;

        let n1 = encode(b"AB", &mut frame_buf[pos..]);
        pos += n1;
        let n2 = encode(b"CD", &mut frame_buf[pos..]);
        pos += n2;

        let mut decoder = Decoder::new();
        let mut results = Vec::new();
        for &byte in &frame_buf[..pos] {
            if let Some(data) = decoder.feed(byte) {
                results.push(data.to_vec());
            }
        }
        assert_eq!(results.len(), 2);
        assert_eq!(results[0], b"AB");
        assert_eq!(results[1], b"CD");
    }

    #[test]
    fn decode_with_garbage_prefix() {
        let payload = b"OK";
        let mut frame = [0u8; 64];
        let n = encode(payload, &mut frame);

        // Prepend garbage
        let mut with_garbage = vec![0x12, 0x34, 0x56];
        with_garbage.extend_from_slice(&frame[..n]);

        let mut decoder = Decoder::new();
        let mut result = None;
        for &byte in &with_garbage {
            if let Some(data) = decoder.feed(byte) {
                result = Some(data.to_vec());
                break;
            }
        }
        assert_eq!(result.unwrap(), payload);
    }

    #[test]
    fn frame_size_matches_encode() {
        let payload = b"Hello, World!";
        let expected = frame_size(payload.len());
        let mut buf = [0u8; 64];
        let actual = encode(payload, &mut buf);
        assert_eq!(expected, actual);
    }
}
