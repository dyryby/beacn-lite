//! USB session loop, isolated behind [`DeviceSession`].
//!
//! Hardware uses `nusb` (WinUSB on Windows, usbfs on Linux). Tests talk to a
//! scripted session and never open a bus. A supervisor thread reconnects
//! after unplug; failures stay on that thread and cannot take the UI down.

use crate::protocol::{
    self, DeviceModel, FirmwareVersion, InputEvent, LedId, Rgba, SimpleCommand, VENDOR_ID,
};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectedDevice {
    pub model: DeviceModel,
    pub serial: String,
    pub firmware: FirmwareVersion,
    pub product_name: String,
    pub location: String,
    pub notify_mode: bool,
}

#[derive(Debug, Clone)]
pub struct DesiredOutput {
    pub display_brightness: u8,
    pub dim_after_secs: u16,
    /// `0` means the app never blanks the screen.
    pub screen_off_after_secs: u16,
    pub leds: Vec<(LedId, Rgba)>,
    pub frame: Option<Vec<u8>>,
    pub generation: u64,
}

impl Default for DesiredOutput {
    fn default() -> Self {
        Self {
            display_brightness: 40,
            dim_after_secs: 180,
            screen_off_after_secs: 0,
            leds: Vec::new(),
            frame: None,
            generation: 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum UsbEvent {
    Connected(ConnectedDevice),
    Disconnected { reason: String },
    Inputs(Vec<InputEvent>),
}

#[derive(Debug, thiserror::Error)]
pub enum UsbError {
    #[error("no Beacn Mix or Mix Create is plugged in")]
    NotFound,
    #[error("{0}")]
    Message(String),
    #[error(transparent)]
    Protocol(#[from] protocol::ProtocolError),
}

pub trait DeviceSession {
    fn write(&mut self, data: &[u8]) -> Result<(), UsbError>;
    fn read(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>, UsbError>;
}

pub struct UsbHandle {
    pub events: Receiver<UsbEvent>,
    pub desired: Arc<Mutex<DesiredOutput>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl UsbHandle {
    /// Background scan and reconnect loop for real hardware.
    pub fn spawn() -> Self {
        let (tx, rx) = mpsc::channel();
        let desired = Arc::new(Mutex::new(DesiredOutput::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let desired_thread = Arc::clone(&desired);
        let stop_thread = Arc::clone(&stop);
        let thread = thread::Builder::new()
            .name("beacn-usb".into())
            .spawn(move || supervisor(tx, desired_thread, stop_thread))
            .expect("usb thread");
        Self {
            events: rx,
            desired,
            stop,
            thread: Some(thread),
        }
    }

    /// No hardware thread. Demo mode and unit tests drive the engine directly.
    pub fn idle() -> Self {
        let (_tx, rx) = mpsc::channel();
        Self {
            events: rx,
            desired: Arc::new(Mutex::new(DesiredOutput::default())),
            stop: Arc::new(AtomicBool::new(true)),
            thread: None,
        }
    }

    pub fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for UsbHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub fn lock_desired(desired: &Mutex<DesiredOutput>) -> MutexGuard<'_, DesiredOutput> {
    desired.lock().unwrap_or_else(|err| err.into_inner())
}

fn supervisor(events: Sender<UsbEvent>, desired: Arc<Mutex<DesiredOutput>>, stop: Arc<AtomicBool>) {
    let mut last_missing_log = Instant::now() - Duration::from_secs(30);
    while !stop.load(Ordering::Relaxed) {
        match open_hardware() {
            Ok((mut session, info)) => {
                let result =
                    drive_session(&mut *session, &desired, &events, &stop, None, Some(info));
                match result {
                    Ok(()) => {
                        let _ = events.send(UsbEvent::Disconnected {
                            reason: "stopped".into(),
                        });
                        break;
                    }
                    Err(err) => {
                        log::warn!("device session ended: {err}");
                        let _ = events.send(UsbEvent::Disconnected {
                            reason: err.to_string(),
                        });
                        thread::sleep(Duration::from_millis(400));
                    }
                }
            }
            Err(UsbError::NotFound) => {
                if last_missing_log.elapsed() > Duration::from_secs(8) {
                    log::info!("waiting for a Beacn Mix or Mix Create");
                    last_missing_log = Instant::now();
                }
                thread::sleep(Duration::from_millis(500));
            }
            Err(err) => {
                log::warn!("could not open Beacn device: {err}");
                let _ = events.send(UsbEvent::Disconnected {
                    reason: err.to_string(),
                });
                thread::sleep(Duration::from_secs(1));
            }
        }
    }
}

/// Run one device until `stop`, `max_loops`, or an I/O error.
///
/// When `preset` is set, the identity probe has already happened (the
/// hardware opener does it once). Otherwise this function probes first.
pub fn drive_session(
    session: &mut dyn DeviceSession,
    desired: &Mutex<DesiredOutput>,
    events: &Sender<UsbEvent>,
    stop: &AtomicBool,
    max_loops: Option<u32>,
    preset: Option<ConnectedDevice>,
) -> Result<(), UsbError> {
    let info = match preset {
        Some(info) => info,
        None => handshake(session)?,
    };
    let notify = info.notify_mode;
    let _ = events.send(UsbEvent::Connected(info));

    write_simple(session, &SimpleCommand::SetEnabled(true))?;
    let mut buttons = 0u16;
    let mut applied_gen = 0u64;
    let mut last_activity = Instant::now();
    let mut panel = IdlePanel::Awake;
    let mut loops = 0u32;

    loop {
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        if let Some(max) = max_loops {
            if loops >= max {
                return Ok(());
            }
            loops += 1;
        }

        let snapshot = lock_desired(desired).clone();
        // Screen redraws are not knob activity. Resetting the idle clock here
        // kept the backlight at full brightness forever.
        if snapshot.generation != applied_gen {
            // A new frame, including a scrolling title, is not a reason to
            // wake a dim or blank panel.
            for (led, color) in &snapshot.leds {
                write_simple(
                    session,
                    &SimpleCommand::SetButtonColor {
                        led: *led,
                        color: *color,
                    },
                )?;
            }
            if let Some(frame) = snapshot.frame.as_deref() {
                send_image(session, frame)?;
            }
            write_simple(session, &SimpleCommand::Ping)?;
            apply_panel(session, panel, snapshot.display_brightness)?;
            applied_gen = snapshot.generation;
        }
        // Idle still advances while frames are being sent, so a scrolling
        // title does not hold the backlight on.
        let next = idle_panel(
            last_activity.elapsed().as_secs(),
            snapshot.dim_after_secs,
            snapshot.screen_off_after_secs,
        );
        if next != panel {
            if panel == IdlePanel::Off && next != IdlePanel::Off {
                write_simple(session, &SimpleCommand::SetEnabled(true))?;
            }
            apply_panel(session, next, snapshot.display_brightness)?;
            panel = next;
        }

        let report = if notify {
            session.read(Duration::from_millis(50))?
        } else {
            write_simple(session, &SimpleCommand::PollInputs)?;
            session.read(Duration::from_millis(80))?
        };
        if let Some(report) = report {
            match protocol::decode_input_report(&report, buttons) {
                Ok((inputs, next)) => {
                    buttons = next;
                    if !inputs.is_empty() {
                        last_activity = Instant::now();
                        if panel != IdlePanel::Awake {
                            if panel == IdlePanel::Off {
                                write_simple(session, &SimpleCommand::SetEnabled(true))?;
                            }
                            let level = lock_desired(desired).display_brightness;
                            apply_panel(session, IdlePanel::Awake, level)?;
                            panel = IdlePanel::Awake;
                        }
                        let _ = events.send(UsbEvent::Inputs(inputs));
                    }
                }
                Err(err) => log::debug!("ignored input report: {err}"),
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdlePanel {
    Awake,
    Dim,
    Off,
}

/// Host-side idle policy. The firmware has no dim or sleep timer we can set.
/// `0` for either timeout means "never".
pub fn idle_panel(elapsed_secs: u64, dim_after: u16, off_after: u16) -> IdlePanel {
    let off = u64::from(off_after);
    let dim = u64::from(dim_after);
    if off > 0 && elapsed_secs >= off {
        IdlePanel::Off
    } else if dim > 0 && elapsed_secs >= dim {
        IdlePanel::Dim
    } else {
        IdlePanel::Awake
    }
}

fn apply_panel(
    session: &mut dyn DeviceSession,
    panel: IdlePanel,
    awake_brightness: u8,
) -> Result<(), UsbError> {
    match panel {
        IdlePanel::Awake => {
            write_simple(
                session,
                &SimpleCommand::SetDisplayBrightness(awake_brightness),
            )?;
        }
        IdlePanel::Dim => {
            // The protocol's darkest backlight step is 1, not 0.
            write_simple(session, &SimpleCommand::SetDisplayBrightness(1))?;
        }
        IdlePanel::Off => {
            write_simple(session, &SimpleCommand::SetEnabled(false))?;
        }
    }
    Ok(())
}

fn handshake(session: &mut dyn DeviceSession) -> Result<ConnectedDevice, UsbError> {
    for packet in protocol::identity_probe() {
        session.write(&packet)?;
    }
    let payload = session
        .read(Duration::from_secs(2))?
        .ok_or_else(|| UsbError::Message("timed out waiting for device identity".into()))?;
    let (firmware, serial) = protocol::parse_identity(&payload)?;
    Ok(ConnectedDevice {
        model: DeviceModel::Mix,
        serial,
        firmware,
        product_name: "Beacn".into(),
        location: "probe".into(),
        notify_mode: firmware.uses_input_notify(),
    })
}

fn send_image(session: &mut dyn DeviceSession, jpeg: &[u8]) -> Result<(), UsbError> {
    let chunks = protocol::build_image_chunks(0, 0, jpeg)?;
    for chunk in &chunks {
        let mut last = None;
        for _ in 0..3 {
            match session.write(chunk) {
                Ok(()) => {
                    last = None;
                    break;
                }
                Err(err) => {
                    last = Some(err);
                    thread::sleep(Duration::from_millis(20));
                }
            }
        }
        if let Some(err) = last {
            return Err(err);
        }
    }
    Ok(())
}

fn write_simple(session: &mut dyn DeviceSession, command: &SimpleCommand) -> Result<(), UsbError> {
    session.write(&protocol::encode_simple(command)?)
}

fn open_hardware() -> Result<(Box<dyn DeviceSession>, ConnectedDevice), UsbError> {
    let mut session = NusbSession::open()?;
    for packet in protocol::identity_probe() {
        session.write(&packet)?;
    }
    let payload = session
        .read(Duration::from_secs(2))?
        .ok_or_else(|| UsbError::Message("timed out waiting for device identity".into()))?;
    let (firmware, serial) = protocol::parse_identity(&payload)?;
    let mut info = session.info.clone();
    info.firmware = firmware;
    info.serial = serial;
    info.notify_mode = firmware.uses_input_notify();
    Ok((Box::new(session), info))
}

struct NusbSession {
    out_ep: nusb::Endpoint<nusb::transfer::Interrupt, nusb::transfer::Out>,
    in_ep: nusb::Endpoint<nusb::transfer::Interrupt, nusb::transfer::In>,
    info: ConnectedDevice,
    _interface: nusb::Interface,
    _device: nusb::Device,
}

impl NusbSession {
    fn open() -> Result<Self, UsbError> {
        use nusb::transfer::{In, Interrupt, Out};
        use nusb::MaybeFuture;

        let listed = nusb::list_devices()
            .wait()
            .map_err(|err| UsbError::Message(format!("usb list failed: {err}")))?;
        let found = listed
            .into_iter()
            .find(|device| {
                device.vendor_id() == VENDOR_ID
                    && DeviceModel::from_pid(device.product_id()).is_some()
            })
            .ok_or(UsbError::NotFound)?;
        let model = DeviceModel::from_pid(found.product_id()).ok_or(UsbError::NotFound)?;
        let product_name = found.product_string().unwrap_or(model.label()).to_string();
        let location = format!("{}.{}", found.bus_id(), found.device_address());
        let device = found
            .open()
            .wait()
            .map_err(|err| UsbError::Message(format!("open failed: {err}")))?;
        let interface = device.claim_interface(0).wait().map_err(|err| {
            UsbError::Message(format!(
                "could not claim interface 0 ({err}). Close the official Beacn app. \
                 On Windows the control interface also has to be bound to WinUSB."
            ))
        })?;
        if let Err(err) = interface.set_alt_setting(1).wait() {
            log::warn!("alternate setting 1 was not accepted ({err}); using the current setting");
        }
        let out_ep = interface
            .endpoint::<Interrupt, Out>(0x03)
            .map_err(|err| UsbError::Message(format!("interrupt OUT 0x03: {err}")))?;
        let in_ep = interface
            .endpoint::<Interrupt, In>(0x83)
            .map_err(|err| UsbError::Message(format!("interrupt IN 0x83: {err}")))?;
        Ok(Self {
            out_ep,
            in_ep,
            info: ConnectedDevice {
                model,
                serial: String::new(),
                firmware: FirmwareVersion {
                    major: 0,
                    minor: 0,
                    patch: 0,
                    build: 0,
                },
                product_name,
                location,
                notify_mode: false,
            },
            _interface: interface,
            _device: device,
        })
    }
}

impl DeviceSession for NusbSession {
    fn write(&mut self, data: &[u8]) -> Result<(), UsbError> {
        let completion = self
            .out_ep
            .transfer_blocking(data.to_vec().into(), Duration::from_secs(2));
        completion
            .status
            .map_err(|err| UsbError::Message(format!("usb write failed: {err}")))?;
        Ok(())
    }

    fn read(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>, UsbError> {
        let packet = self.in_ep.max_packet_size().max(64);
        let completion = self
            .in_ep
            .transfer_blocking(nusb::transfer::Buffer::new(packet), timeout);
        match completion.status {
            Ok(()) => {
                let n = completion.actual_len.min(completion.buffer.len());
                Ok(Some(completion.buffer[..n].to_vec()))
            }
            Err(nusb::transfer::TransferError::Cancelled) => Ok(None),
            Err(err) => Err(UsbError::Message(format!("usb read failed: {err}"))),
        }
    }
}

/// In-memory device used by unit tests.
#[derive(Debug)]
pub struct ScriptedSession {
    pub writes: Vec<Vec<u8>>,
    reads: VecDeque<Result<Option<Vec<u8>>, String>>,
    fail_write: bool,
}

impl ScriptedSession {
    pub fn new(reads: Vec<Result<Option<Vec<u8>>, String>>) -> Self {
        Self {
            writes: Vec::new(),
            reads: reads.into(),
            fail_write: false,
        }
    }
}

impl DeviceSession for ScriptedSession {
    fn write(&mut self, data: &[u8]) -> Result<(), UsbError> {
        if self.fail_write {
            return Err(UsbError::Message("write failed".into()));
        }
        self.writes.push(data.to_vec());
        Ok(())
    }

    fn read(&mut self, _timeout: Duration) -> Result<Option<Vec<u8>>, UsbError> {
        match self.reads.pop_front() {
            Some(Ok(buf)) => Ok(buf),
            Some(Err(err)) => Err(UsbError::Message(err)),
            None => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{ButtonId, ButtonState, DialId};

    fn identity_payload() -> Vec<u8> {
        // 1.2.0.90 — polling firmware.
        let word = (1u32 << 28) | (2 << 24) | 90;
        let mut payload = vec![0, 0, 0, 0];
        payload.extend_from_slice(&word.to_le_bytes());
        payload.extend_from_slice(b"ABC123\0");
        payload
    }

    fn dial_report() -> Vec<u8> {
        let mut report = vec![0u8; 64];
        report[5] = 2; // dial 2, +2
        report[8] = 0x02; // bit 9, dial 2 pressed (big endian high byte)
        report
    }

    #[test]
    fn scripted_poll_session_enables_device_and_emits_input() {
        let mut session = ScriptedSession::new(vec![Ok(Some(dial_report()))]);
        let desired = Mutex::new(DesiredOutput {
            generation: 1,
            display_brightness: 40,
            dim_after_secs: 180,
            screen_off_after_secs: 0,
            leds: vec![(LedId::Dial1, Rgba::new(1, 2, 3))],
            frame: Some(vec![1, 2, 3, 4]),
        });
        let (tx, rx) = mpsc::channel();
        let stop = AtomicBool::new(false);
        let info = ConnectedDevice {
            model: DeviceModel::MixCreate,
            serial: "ABC123".into(),
            firmware: FirmwareVersion {
                major: 1,
                minor: 2,
                patch: 0,
                build: 90,
            },
            product_name: "Mix Create".into(),
            location: "1.2".into(),
            notify_mode: false,
        };
        drive_session(&mut session, &desired, &tx, &stop, Some(1), Some(info)).unwrap();

        let connected = rx.recv().unwrap();
        match connected {
            UsbEvent::Connected(device) => {
                assert_eq!(device.model, DeviceModel::MixCreate);
                assert!(!device.notify_mode);
            }
            other => panic!("unexpected {other:?}"),
        }
        let inputs = rx.recv().unwrap();
        match inputs {
            UsbEvent::Inputs(events) => {
                assert!(events.contains(&InputEvent::Dial {
                    dial: DialId::Dial2,
                    delta: 2
                }));
                assert!(events.contains(&InputEvent::Button {
                    button: ButtonId::Dial2,
                    state: ButtonState::Pressed
                }));
            }
            other => panic!("unexpected {other:?}"),
        }

        assert!(session
            .writes
            .iter()
            .any(|w| w == &[0, 1, 0, 4, 0, 0, 0, 0]));
        assert!(session.writes.iter().any(|w| w == &[0, 0, 0, 5]), "poll");
        assert!(session
            .writes
            .iter()
            .any(|w| w.len() == 1024 && w[3] == 0x50));
        assert!(session.writes.iter().any(|w| w == &[0, 0, 0, 0xf1]));
        assert!(
            session
                .writes
                .iter()
                .all(|packet| packet.get(0..4) != Some(&[1, 7, 0, 4])),
            "knob brightness is not sent"
        );
    }

    #[test]
    fn handshake_reads_serial_and_notify_flag() {
        let mut payload = identity_payload();
        // Force the old notify firmware: 1.2.0.10
        let word = (1u32 << 28) | (2 << 24) | 10;
        payload[4..8].copy_from_slice(&word.to_le_bytes());
        let mut session = ScriptedSession::new(vec![Ok(Some(payload))]);
        let info = handshake(&mut session).unwrap();
        assert_eq!(info.serial, "ABC123");
        assert!(info.notify_mode);
        assert_eq!(session.writes[0], vec![0, 0, 0, 0]);
        assert_eq!(session.writes[1], vec![0, 0, 0, 1]);
    }

    #[test]
    fn write_error_ends_the_session() {
        let mut session = ScriptedSession::new(vec![]);
        session.fail_write = true;
        let desired = Mutex::new(DesiredOutput::default());
        let (tx, _rx) = mpsc::channel();
        let stop = AtomicBool::new(false);
        let err = drive_session(
            &mut session,
            &desired,
            &tx,
            &stop,
            Some(1),
            Some(ConnectedDevice {
                model: DeviceModel::Mix,
                serial: "X".into(),
                firmware: FirmwareVersion {
                    major: 1,
                    minor: 0,
                    patch: 0,
                    build: 1,
                },
                product_name: "Mix".into(),
                location: "test".into(),
                notify_mode: true,
            }),
        )
        .unwrap_err();
        assert!(err.to_string().contains("write failed"));
    }

    #[test]
    fn never_dim_or_sleep_stays_awake() {
        assert_eq!(idle_panel(10_000, 0, 0), IdlePanel::Awake);
        assert_eq!(idle_panel(10, 180, 0), IdlePanel::Awake);
        assert_eq!(idle_panel(180, 180, 0), IdlePanel::Dim);
        assert_eq!(idle_panel(60, 180, 300), IdlePanel::Awake);
        assert_eq!(idle_panel(180, 180, 300), IdlePanel::Dim);
        assert_eq!(idle_panel(300, 180, 300), IdlePanel::Off);
        assert_eq!(idle_panel(30, 0, 60), IdlePanel::Awake);
        assert_eq!(idle_panel(60, 0, 60), IdlePanel::Off);
        // Dim with "turn screen off" set to never must dim, and must not blank.
        assert_eq!(idle_panel(29, 30, 0), IdlePanel::Awake);
        assert_eq!(idle_panel(30, 30, 0), IdlePanel::Dim);
        assert_eq!(idle_panel(86_400, 30, 0), IdlePanel::Dim);
        // Both never: stay at the chosen brightness no matter how long it sits.
        assert_eq!(idle_panel(86_400, 0, 0), IdlePanel::Awake);
    }
}
