//! Beacn Mix / Mix Create USB message codec.
//!
//! Packet layouts follow the reverse-engineered protocol documented by
//! beacn-lib (MIT, Craig McLure). Both products speak the same control
//! protocol on interrupt endpoints 0x03 (host to device) and 0x83 (device
//! to host), interface 0, alternate setting 1. The Mix simply has fewer
//! physical buttons; firmware ignores the ones it does not have.

use serde::{Deserialize, Serialize};
use std::fmt;

pub const VENDOR_ID: u16 = 0x33AE;
pub const PID_MIX: u16 = 0x0004;
pub const PID_MIX_CREATE: u16 = 0x0007;

/// Display resolution reported for both control surfaces.
pub const DISPLAY_WIDTH: u32 = 800;
pub const DISPLAY_HEIGHT: u32 = 480;

/// JPEG payload bytes packed into each 1024-byte image transfer.
const IMAGE_CHUNK_DATA: usize = 1020;
const IMAGE_CHUNK_LEN: usize = 1024;

/// Firmware at or before this build pushes input reports on its own.
/// Newer firmware waits for an explicit poll.
const NOTIFY_MAX: FirmwareVersion = FirmwareVersion {
    major: 1,
    minor: 2,
    patch: 0,
    build: 80,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceModel {
    Mix,
    MixCreate,
}

impl Default for DeviceModel {
    fn default() -> Self {
        Self::Mix
    }
}

impl DeviceModel {
    pub fn from_pid(pid: u16) -> Option<Self> {
        match pid {
            PID_MIX => Some(Self::Mix),
            PID_MIX_CREATE => Some(Self::MixCreate),
            _ => None,
        }
    }

    pub fn pid(self) -> u16 {
        match self {
            Self::Mix => PID_MIX,
            Self::MixCreate => PID_MIX_CREATE,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Mix => "Beacn Mix",
            Self::MixCreate => "Beacn Mix Create",
        }
    }

    pub fn dial_count(self) -> usize {
        match self {
            Self::Mix | Self::MixCreate => 4,
        }
    }

    /// Page and audience-mix buttons exist on the Mix Create. The Mix
    /// firmware accepts the same ids and ignores the ones it lacks.
    pub fn has_page_buttons(self) -> bool {
        matches!(self, Self::MixCreate)
    }
}

impl fmt::Display for DeviceModel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FirmwareVersion {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
    pub build: u32,
}

impl FirmwareVersion {
    pub fn uses_input_notify(self) -> bool {
        self <= NOTIFY_MAX
    }
}

impl fmt::Display for FirmwareVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}.{}.{}.{}",
            self.major, self.minor, self.patch, self.build
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DialId {
    Dial1 = 0,
    Dial2 = 1,
    Dial3 = 2,
    Dial4 = 3,
}

impl DialId {
    pub fn index(self) -> usize {
        self as usize
    }

    pub fn from_index(index: usize) -> Option<Self> {
        match index {
            0 => Some(Self::Dial1),
            1 => Some(Self::Dial2),
            2 => Some(Self::Dial3),
            3 => Some(Self::Dial4),
            _ => None,
        }
    }

    pub const ALL: [DialId; 4] = [Self::Dial1, Self::Dial2, Self::Dial3, Self::Dial4];
}

impl fmt::Display for DialId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Dial {}", self.index() + 1)
    }
}

/// Button bit positions inside the 16-bit mask at report bytes 8..10.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ButtonId {
    AudienceMix = 0,
    PageLeft = 1,
    PageRight = 2,
    Dial1 = 8,
    Dial2 = 9,
    Dial3 = 10,
    Dial4 = 11,
    Audience1 = 12,
    Audience2 = 13,
    Audience3 = 14,
    Audience4 = 15,
}

impl ButtonId {
    pub fn bit(self) -> u16 {
        1u16 << (self as u16)
    }

    pub fn dial(self) -> Option<DialId> {
        match self {
            Self::Dial1 => Some(DialId::Dial1),
            Self::Dial2 => Some(DialId::Dial2),
            Self::Dial3 => Some(DialId::Dial3),
            Self::Dial4 => Some(DialId::Dial4),
            _ => None,
        }
    }

    pub const ALL: [ButtonId; 11] = [
        Self::AudienceMix,
        Self::PageLeft,
        Self::PageRight,
        Self::Dial1,
        Self::Dial2,
        Self::Dial3,
        Self::Dial4,
        Self::Audience1,
        Self::Audience2,
        Self::Audience3,
        Self::Audience4,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonState {
    Pressed,
    Released,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputEvent {
    Dial {
        dial: DialId,
        delta: i8,
    },
    Button {
        button: ButtonId,
        state: ButtonState,
    },
}

/// LED index used by the button-colour message. Dial order matches [`DialId`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LedId {
    Dial1 = 0,
    Dial2 = 1,
    Dial3 = 2,
    Dial4 = 3,
    Mix = 4,
    Left = 5,
    Right = 6,
}

impl LedId {
    pub fn for_dial(dial: DialId) -> Self {
        match dial {
            DialId::Dial1 => Self::Dial1,
            DialId::Dial2 => Self::Dial2,
            DialId::Dial3 => Self::Dial3,
            DialId::Dial4 => Self::Dial4,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgba {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
    pub alpha: u8,
}

impl Rgba {
    pub const fn new(red: u8, green: u8, blue: u8) -> Self {
        Self {
            red,
            green,
            blue,
            alpha: 255,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SimpleCommand {
    /// Keep the firmware session awake.
    Ping,
    /// `enabled == false` asks the unit to ignore the host and blank itself.
    SetEnabled(bool),
    /// Display backlight, 1..=100.
    SetDisplayBrightness(u8),
    /// Knob LED intensity, 0..=10.
    SetButtonBrightness(u8),
    SetButtonColor {
        led: LedId,
        color: Rgba,
    },
    /// Ask newer firmware for a fresh input report.
    PollInputs,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ProtocolError {
    #[error("display brightness must be 1..=100, got {0}")]
    Brightness(u8),
    #[error("button brightness must be 0..=10, got {0}")]
    ButtonBrightness(u8),
    #[error("input report is {0} bytes, need at least 10")]
    ShortReport(usize),
    #[error("image is empty")]
    EmptyImage,
    #[error("identity payload is too short")]
    ShortIdentity,
}

pub fn encode_simple(command: &SimpleCommand) -> Result<Vec<u8>, ProtocolError> {
    let bytes = match command {
        SimpleCommand::Ping => vec![0, 0, 0, 0xf1],
        SimpleCommand::PollInputs => vec![0, 0, 0, 5],
        // The enable flag on the wire is inverted: 0 enables, 1 disables.
        SimpleCommand::SetEnabled(enabled) => {
            let value = if *enabled { 0 } else { 1 };
            vec![0, 1, 0, 4, value, 0, 0, 0]
        }
        SimpleCommand::SetDisplayBrightness(level) => {
            if !(1..=100).contains(level) {
                return Err(ProtocolError::Brightness(*level));
            }
            vec![0, 0, 0, 4, *level, 0, 0, 0]
        }
        SimpleCommand::SetButtonBrightness(level) => {
            if *level > 10 {
                return Err(ProtocolError::ButtonBrightness(*level));
            }
            vec![1, 7, 0, 4, *level, 0, 0, 0]
        }
        SimpleCommand::SetButtonColor { led, color } => vec![
            1,
            *led as u8,
            0,
            4,
            color.blue,
            color.green,
            color.red,
            color.alpha,
        ],
    };
    Ok(bytes)
}

/// Two short writes used once after claiming the interface. The following
/// IN transfer carries firmware version and serial.
pub fn identity_probe() -> [[u8; 4]; 2] {
    [[0, 0, 0, 0x00], [0, 0, 0, 0x01]]
}

pub fn parse_identity(payload: &[u8]) -> Result<(FirmwareVersion, String), ProtocolError> {
    if payload.len() < 8 {
        return Err(ProtocolError::ShortIdentity);
    }
    let version_word = u32::from_le_bytes(payload[4..8].try_into().expect("4 bytes"));
    let version = FirmwareVersion {
        major: version_word >> 28,
        minor: (version_word >> 24) & 0xf,
        patch: (version_word >> 16) & 0xff,
        build: version_word & 0xffff,
    };
    let mut serial = String::new();
    for &byte in payload.get(8..).unwrap_or(&[]) {
        if byte == 0 {
            break;
        }
        let ch = byte as char;
        if ch.is_ascii_alphanumeric() {
            serial.push(ch);
        }
    }
    if serial.is_empty() {
        serial = "unknown".to_string();
    }
    Ok((version, serial))
}

/// Split a JPEG into the 1024-byte transfers the panel expects.
///
/// Each data transfer is `[index u24 le][0x50][up to 1020 jpeg bytes]`.
/// A final transfer marked `FF FF FF 50` carries `len-1`, then the
/// destination x and y as little-endian u32s.
pub fn build_image_chunks(
    x: u32,
    y: u32,
    jpeg: &[u8],
) -> Result<Vec<[u8; IMAGE_CHUNK_LEN]>, ProtocolError> {
    if jpeg.is_empty() {
        return Err(ProtocolError::EmptyImage);
    }
    let mut chunks = Vec::new();
    for (index, part) in jpeg.chunks(IMAGE_CHUNK_DATA).enumerate() {
        let mut packet = [0u8; IMAGE_CHUNK_LEN];
        write_u24_le(&mut packet[0..3], index as u32);
        packet[3] = 0x50;
        packet[4..4 + part.len()].copy_from_slice(part);
        chunks.push(packet);
    }
    let mut end = [0u8; IMAGE_CHUNK_LEN];
    end[0] = 0xff;
    end[1] = 0xff;
    end[2] = 0xff;
    end[3] = 0x50;
    end[4..8].copy_from_slice(&((jpeg.len() as u32).wrapping_sub(1)).to_le_bytes());
    end[8..12].copy_from_slice(&x.to_le_bytes());
    end[12..16].copy_from_slice(&y.to_le_bytes());
    chunks.push(end);
    Ok(chunks)
}

/// Decode one 64-byte (or longer) input report.
///
/// Dial bytes 4..8 are per-detent deltas interpreted as signed. Button
/// bytes 8..10 are a big-endian bitmask. Button events fire only on edges
/// relative to `previous_buttons`.
pub fn decode_input_report(
    report: &[u8],
    previous_buttons: u16,
) -> Result<(Vec<InputEvent>, u16), ProtocolError> {
    if report.len() < 10 {
        return Err(ProtocolError::ShortReport(report.len()));
    }
    let mut events = Vec::new();
    for dial in DialId::ALL {
        let raw = report[4 + dial.index()];
        if raw != 0 {
            events.push(InputEvent::Dial {
                dial,
                delta: raw as i8,
            });
        }
    }
    let buttons = u16::from_be_bytes([report[8], report[9]]);
    for button in ButtonId::ALL {
        let now = buttons & button.bit() != 0;
        let was = previous_buttons & button.bit() != 0;
        if now != was {
            events.push(InputEvent::Button {
                button,
                state: if now {
                    ButtonState::Pressed
                } else {
                    ButtonState::Released
                },
            });
        }
    }
    Ok((events, buttons))
}

fn write_u24_le(buf: &mut [u8], value: u32) {
    buf[0] = (value & 0xff) as u8;
    buf[1] = ((value >> 8) & 0xff) as u8;
    buf[2] = ((value >> 16) & 0xff) as u8;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pids_round_trip() {
        assert_eq!(DeviceModel::from_pid(PID_MIX), Some(DeviceModel::Mix));
        assert_eq!(
            DeviceModel::from_pid(PID_MIX_CREATE),
            Some(DeviceModel::MixCreate)
        );
        assert_eq!(DeviceModel::from_pid(0x0001), None);
        assert_eq!(DeviceModel::Mix.pid(), PID_MIX);
        assert!(DeviceModel::MixCreate.has_page_buttons());
        assert!(!DeviceModel::Mix.has_page_buttons());
    }

    #[test]
    fn simple_commands_match_known_layout() {
        assert_eq!(
            encode_simple(&SimpleCommand::Ping).unwrap(),
            vec![0, 0, 0, 0xf1]
        );
        assert_eq!(
            encode_simple(&SimpleCommand::PollInputs).unwrap(),
            vec![0, 0, 0, 5]
        );
        assert_eq!(
            encode_simple(&SimpleCommand::SetEnabled(true)).unwrap(),
            vec![0, 1, 0, 4, 0, 0, 0, 0]
        );
        assert_eq!(
            encode_simple(&SimpleCommand::SetEnabled(false)).unwrap(),
            vec![0, 1, 0, 4, 1, 0, 0, 0]
        );
        assert_eq!(
            encode_simple(&SimpleCommand::SetDisplayBrightness(40)).unwrap(),
            vec![0, 0, 0, 4, 40, 0, 0, 0]
        );
        assert_eq!(
            encode_simple(&SimpleCommand::SetButtonBrightness(8)).unwrap(),
            vec![1, 7, 0, 4, 8, 0, 0, 0]
        );
        let color = encode_simple(&SimpleCommand::SetButtonColor {
            led: LedId::Dial2,
            color: Rgba {
                red: 1,
                green: 2,
                blue: 3,
                alpha: 4,
            },
        })
        .unwrap();
        assert_eq!(color, vec![1, 1, 0, 4, 3, 2, 1, 4]);
        assert!(encode_simple(&SimpleCommand::SetDisplayBrightness(0)).is_err());
        assert!(encode_simple(&SimpleCommand::SetButtonBrightness(11)).is_err());
    }

    #[test]
    fn image_chunks_header_and_terminator() {
        let jpeg = [9u8, 8, 7, 6];
        let chunks = build_image_chunks(12, 34, &jpeg).unwrap();
        assert_eq!(chunks.len(), 2);
        assert_eq!(&chunks[0][0..8], &[0, 0, 0, 0x50, 9, 8, 7, 6]);
        assert!(chunks[0][8..].iter().all(|b| *b == 0));
        assert_eq!(&chunks[1][0..4], &[0xff, 0xff, 0xff, 0x50]);
        assert_eq!(&chunks[1][4..8], &3u32.to_le_bytes());
        assert_eq!(&chunks[1][8..12], &12u32.to_le_bytes());
        assert_eq!(&chunks[1][12..16], &34u32.to_le_bytes());
    }

    #[test]
    fn image_chunks_split_every_1020_bytes() {
        let jpeg = vec![7u8; IMAGE_CHUNK_DATA + 3];
        let chunks = build_image_chunks(0, 0, &jpeg).unwrap();
        assert_eq!(chunks.len(), 3);
        assert_eq!(chunks[0][3], 0x50);
        assert_eq!(&chunks[1][0..4], &[1, 0, 0, 0x50]);
        assert_eq!(&chunks[1][4..7], &[7, 7, 7]);
        assert_eq!(chunks[2][0], 0xff);
        assert!(build_image_chunks(0, 0, &[]).is_err());
    }

    #[test]
    fn input_report_dials_and_button_edges() {
        let mut report = [0u8; 64];
        report[4] = 0xff; // dial 1, delta -1
        report[6] = 3; // dial 3, delta +3
        report[8] = 0x01; // bit 8 set: Dial1 pressed (big endian)
        report[9] = 0x01; // bit 0 set: AudienceMix pressed

        let (events, mask) = decode_input_report(&report, 0).unwrap();
        assert_eq!(mask, (1 << 8) | 1);
        assert_eq!(
            events[0],
            InputEvent::Dial {
                dial: DialId::Dial1,
                delta: -1
            }
        );
        assert_eq!(
            events[1],
            InputEvent::Dial {
                dial: DialId::Dial3,
                delta: 3
            }
        );
        assert!(events.iter().any(|e| {
            *e == InputEvent::Button {
                button: ButtonId::Dial1,
                state: ButtonState::Pressed,
            }
        }));
        assert!(events.iter().any(|e| {
            *e == InputEvent::Button {
                button: ButtonId::AudienceMix,
                state: ButtonState::Pressed,
            }
        }));

        let (again, _) = decode_input_report(&report, mask).unwrap();
        assert_eq!(again.len(), 2, "held buttons must not repeat");

        report[8] = 0;
        report[9] = 0;
        report[4] = 0;
        report[6] = 0;
        let (released, mask) = decode_input_report(&report, mask).unwrap();
        assert_eq!(mask, 0);
        assert_eq!(
            released,
            vec![
                InputEvent::Button {
                    button: ButtonId::AudienceMix,
                    state: ButtonState::Released,
                },
                InputEvent::Button {
                    button: ButtonId::Dial1,
                    state: ButtonState::Released,
                },
            ]
        );
        assert!(decode_input_report(&[0, 1, 2], 0).is_err());
    }

    #[test]
    fn identity_and_notify_threshold() {
        let mut payload = vec![0, 0, 0, 0];
        // 1.2.0.81
        let word = (1u32 << 28) | (2 << 24) | 81;
        payload.extend_from_slice(&word.to_le_bytes());
        payload.extend_from_slice(b"SN-12AB\0trailing");
        let (version, serial) = parse_identity(&payload).unwrap();
        assert_eq!(
            version,
            FirmwareVersion {
                major: 1,
                minor: 2,
                patch: 0,
                build: 81
            }
        );
        assert_eq!(serial, "SN12AB");
        assert!(!version.uses_input_notify());

        let old = FirmwareVersion {
            major: 1,
            minor: 2,
            patch: 0,
            build: 80,
        };
        assert!(old.uses_input_notify());
        assert!(parse_identity(&[1, 2, 3]).is_err());
        let (version, serial) = parse_identity(&[0, 0, 0, 0, 0, 0, 0, 0]).unwrap();
        assert_eq!(version.build, 0);
        assert_eq!(serial, "unknown");
    }
}
