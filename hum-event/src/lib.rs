/// Compact input event types for transmission over audio link.
///
/// All events are fixed-size and serialize to a small number of bytes
/// for efficient FSK transmission.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Pointer(PointerEvent),
    Keyboard(KeyboardEvent),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerEvent {
    /// Relative mouse motion. 5 bytes on wire: [0x01] [dx:2] [dy:2]
    Motion { dx: i16, dy: i16 },
    /// Button press/release. 3 bytes on wire: [0x02] [button:1] [state:1]
    Button { button: u8, state: u8 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyboardEvent {
    /// Key press/release. 4 bytes on wire: [0x03] [key:2] [state:1]
    Key { key: u16, state: u8 },
}

/// Button states
pub const STATE_RELEASED: u8 = 0;
pub const STATE_PRESSED: u8 = 1;

/// Common button codes
pub const BTN_LEFT: u8 = 0;
pub const BTN_RIGHT: u8 = 1;
pub const BTN_MIDDLE: u8 = 2;

impl Event {
    /// Serialize to bytes. Returns the number of bytes written.
    /// Buffer must be at least 6 bytes.
    pub fn to_bytes(&self, buf: &mut [u8]) -> usize {
        match self {
            Event::Pointer(p) => p.to_bytes(buf),
            Event::Keyboard(k) => k.to_bytes(buf),
        }
    }

    /// Deserialize from bytes. Returns the event and number of bytes consumed.
    pub fn from_bytes(buf: &[u8]) -> Option<(Self, usize)> {
        if buf.is_empty() {
            return None;
        }
        match buf[0] {
            0x01 | 0x02 => {
                let (p, n) = PointerEvent::from_bytes(buf)?;
                Some((Event::Pointer(p), n))
            }
            0x03 => {
                let (k, n) = KeyboardEvent::from_bytes(buf)?;
                Some((Event::Keyboard(k), n))
            }
            _ => None,
        }
    }
}

impl PointerEvent {
    pub fn to_bytes(&self, buf: &mut [u8]) -> usize {
        match self {
            PointerEvent::Motion { dx, dy } => {
                buf[0] = 0x01;
                buf[1..3].copy_from_slice(&dx.to_le_bytes());
                buf[3..5].copy_from_slice(&dy.to_le_bytes());
                5
            }
            PointerEvent::Button { button, state } => {
                buf[0] = 0x02;
                buf[1] = *button;
                buf[2] = *state;
                3
            }
        }
    }

    pub fn from_bytes(buf: &[u8]) -> Option<(Self, usize)> {
        if buf.is_empty() {
            return None;
        }
        match buf[0] {
            0x01 => {
                if buf.len() < 5 {
                    return None;
                }
                let dx = i16::from_le_bytes([buf[1], buf[2]]);
                let dy = i16::from_le_bytes([buf[3], buf[4]]);
                Some((PointerEvent::Motion { dx, dy }, 5))
            }
            0x02 => {
                if buf.len() < 3 {
                    return None;
                }
                Some((PointerEvent::Button { button: buf[1], state: buf[2] }, 3))
            }
            _ => None,
        }
    }
}

impl KeyboardEvent {
    pub fn to_bytes(&self, buf: &mut [u8]) -> usize {
        match self {
            KeyboardEvent::Key { key, state } => {
                buf[0] = 0x03;
                buf[1..3].copy_from_slice(&key.to_le_bytes());
                buf[3] = *state;
                4
            }
        }
    }

    pub fn from_bytes(buf: &[u8]) -> Option<(Self, usize)> {
        if buf.is_empty() {
            return None;
        }
        match buf[0] {
            0x03 => {
                if buf.len() < 4 {
                    return None;
                }
                let key = u16::from_le_bytes([buf[1], buf[2]]);
                Some((KeyboardEvent::Key { key, state: buf[3] }, 4))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_motion() {
        let evt = Event::Pointer(PointerEvent::Motion { dx: -42, dy: 100 });
        let mut buf = [0u8; 6];
        let n = evt.to_bytes(&mut buf);
        assert_eq!(n, 5);
        let (decoded, n2) = Event::from_bytes(&buf[..n]).unwrap();
        assert_eq!(n, n2);
        assert_eq!(evt, decoded);
    }

    #[test]
    fn roundtrip_button() {
        let evt = Event::Pointer(PointerEvent::Button { button: BTN_LEFT, state: STATE_PRESSED });
        let mut buf = [0u8; 6];
        let n = evt.to_bytes(&mut buf);
        assert_eq!(n, 3);
        let (decoded, n2) = Event::from_bytes(&buf[..n]).unwrap();
        assert_eq!(n, n2);
        assert_eq!(evt, decoded);
    }

    #[test]
    fn roundtrip_key() {
        let evt = Event::Keyboard(KeyboardEvent::Key { key: 0x1E, state: STATE_PRESSED });
        let mut buf = [0u8; 6];
        let n = evt.to_bytes(&mut buf);
        assert_eq!(n, 4);
        let (decoded, n2) = Event::from_bytes(&buf[..n]).unwrap();
        assert_eq!(n, n2);
        assert_eq!(evt, decoded);
    }
}
