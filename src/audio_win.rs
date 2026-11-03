//! WASAPI / Core Audio backend. Compiled only for Windows.
//!
//! Per-application volume uses `ISimpleAudioVolume` on every active render
//! endpoint. "System master" and specific outputs use `IAudioEndpointVolume`.
//!
//! COM on this thread must stay in the single-threaded apartment. `eframe` /
//! `winit` calls `OleInitialize` when the window is created, and that fails
//! with `RPC_E_CHANGED_MODE` if the thread was already initialized as MTA.
//! `WasapiAudio::open` runs on the UI thread before the window exists, so it
//! must not call `CoInitializeEx(COINIT_MULTITHREADED)`.

use super::{exe_names_match, AudioBackend, AudioError, LiveSession};
use crate::config::SlotTarget;
use windows::core::{Interface, GUID, PWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, BOOL};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eConsole, eRender, AudioSessionStateExpired, IAudioSessionControl2, IAudioSessionEnumerator,
    IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator,
    DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
    STGM_READ,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;

const RPC_E_CHANGED_MODE: i32 = 0x80010106u32 as i32;

pub struct WasapiAudio;

impl WasapiAudio {
    pub fn open() -> Result<Self, AudioError> {
        // STA, not MTA. See the module comment. Later calls are idempotent
        // (`S_FALSE` once the apartment exists, including after winit's
        // `OleInitialize`).
        ensure_sta()?;
        Ok(Self)
    }
}

/// Initialize this thread as an STA COM apartment, if it is not one already.
///
/// `RPC_E_CHANGED_MODE` is a hard error: the thread is already MTA, and the
/// window cannot be created on it.
pub(crate) fn ensure_sta() -> Result<(), AudioError> {
    unsafe {
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if hr.is_ok() {
            return Ok(());
        }
        if hr.0 == RPC_E_CHANGED_MODE {
            return Err(AudioError::new(
                "this thread is already in the multithreaded COM apartment. \
                 The UI thread must stay single-threaded so the window can call OleInitialize.",
            ));
        }
        Err(AudioError::new(format!(
            "COM init failed ({:#010x})",
            hr.0 as u32
        )))
    }
}

impl AudioBackend for WasapiAudio {
    fn list_sessions(&mut self) -> Result<Vec<LiveSession>, AudioError> {
        ensure_sta()?;
        unsafe { enumerate() }
    }

    fn apply(&mut self, target: &SlotTarget, volume: u8, muted: bool) -> Result<(), AudioError> {
        if matches!(target, SlotTarget::Unassigned) {
            return Ok(());
        }
        ensure_sta()?;
        let scalar = (f32::from(volume) / 100.0).clamp(0.0, 1.0);
        unsafe {
            match target {
                SlotTarget::Master => {
                    let device = default_render()?;
                    set_endpoint_volume(&device, scalar, muted)?;
                }
                SlotTarget::Device { id, .. } => {
                    let device = find_device(id)?;
                    set_endpoint_volume(&device, scalar, muted)?;
                }
                SlotTarget::Application { exe, .. } => {
                    let mut touched = 0usize;
                    for device in render_devices()? {
                        touched += set_app_on_device(&device, exe, scalar, muted)?;
                    }
                    if touched == 0 {
                        log::debug!(
                            "no live WASAPI session for {exe}; the level is saved and applied when it plays"
                        );
                    }
                }
                SlotTarget::Unassigned => {}
            }
        }
        Ok(())
    }
}

unsafe fn enumerate() -> Result<Vec<LiveSession>, AudioError> {
    let enumerator = device_enumerator()?;
    let mut sessions = Vec::new();
    if let Ok(default) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) {
        if let Ok(live) = read_endpoint(&default, SlotTarget::Master, "master".into()) {
            sessions.push(live);
        }
    }
    for device in render_devices()? {
        let id = device_id(&device).unwrap_or_else(|| "unknown".into());
        let name = friendly_name(&device).unwrap_or_else(|| id.clone());
        if let Ok(live) = read_endpoint(
            &device,
            SlotTarget::Device {
                id: id.clone(),
                name,
            },
            format!("device:{id}"),
        ) {
            sessions.push(live);
        }
        if let Ok(found) = read_app_sessions(&device, &id) {
            sessions.extend(found);
        }
    }
    Ok(sessions)
}

unsafe fn device_enumerator() -> Result<IMMDeviceEnumerator, AudioError> {
    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(win_err)
}

unsafe fn default_render() -> Result<IMMDevice, AudioError> {
    device_enumerator()?
        .GetDefaultAudioEndpoint(eRender, eConsole)
        .map_err(win_err)
}

unsafe fn render_devices() -> Result<Vec<IMMDevice>, AudioError> {
    let collection = device_enumerator()?
        .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
        .map_err(win_err)?;
    let count = collection.GetCount().map_err(win_err)?;
    let mut devices = Vec::with_capacity(count as usize);
    for index in 0..count {
        if let Ok(device) = collection.Item(index) {
            devices.push(device);
        }
    }
    Ok(devices)
}

unsafe fn find_device(id: &str) -> Result<IMMDevice, AudioError> {
    for device in render_devices()? {
        if device_id(&device)
            .map(|found| found.eq_ignore_ascii_case(id))
            .unwrap_or(false)
        {
            return Ok(device);
        }
    }
    Err(AudioError::new(format!("audio device not found: {id}")))
}

unsafe fn set_endpoint_volume(
    device: &IMMDevice,
    scalar: f32,
    muted: bool,
) -> Result<(), AudioError> {
    let endpoint: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None).map_err(win_err)?;
    endpoint
        .SetMasterVolumeLevelScalar(scalar, std::ptr::null())
        .map_err(win_err)?;
    endpoint
        .SetMute(BOOL::from(muted), std::ptr::null())
        .map_err(win_err)?;
    Ok(())
}

unsafe fn read_endpoint(
    device: &IMMDevice,
    target: SlotTarget,
    instance_id: String,
) -> Result<LiveSession, AudioError> {
    let endpoint: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None).map_err(win_err)?;
    let volume = endpoint.GetMasterVolumeLevelScalar().map_err(win_err)?;
    let muted = endpoint.GetMute().map_err(win_err)?.as_bool();
    Ok(LiveSession {
        target,
        instance_id,
        volume: scalar_to_percent(volume),
        muted,
    })
}

unsafe fn read_app_sessions(
    device: &IMMDevice,
    device_id: &str,
) -> Result<Vec<LiveSession>, AudioError> {
    let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None).map_err(win_err)?;
    let enumerator = manager.GetSessionEnumerator().map_err(win_err)?;
    Ok(collect_sessions(&enumerator, device_id))
}

unsafe fn collect_sessions(
    enumerator: &IAudioSessionEnumerator,
    device_id: &str,
) -> Vec<LiveSession> {
    let count = enumerator.GetCount().unwrap_or(0);
    let mut sessions = Vec::new();
    for index in 0..count {
        let Ok(control) = enumerator.GetSession(index) else {
            continue;
        };
        if let Ok(state) = control.GetState() {
            if state == AudioSessionStateExpired {
                continue;
            }
        }
        let Ok(control2): Result<IAudioSessionControl2, _> = control.cast() else {
            continue;
        };
        let Ok(pid) = control2.GetProcessId() else {
            continue;
        };
        if pid == 0 {
            continue;
        }
        let Some(exe) = process_exe(pid) else {
            continue;
        };
        let display = take_pwstr(control.GetDisplayName().ok())
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| exe.clone());
        let instance = take_pwstr(control2.GetSessionInstanceIdentifier().ok())
            .unwrap_or_else(|| format!("{device_id}:{pid}:{index}"));
        let Ok(simple): Result<ISimpleAudioVolume, _> = control.cast() else {
            continue;
        };
        let volume = simple.GetMasterVolume().unwrap_or(1.0);
        let muted = simple
            .GetMute()
            .map(|value| value.as_bool())
            .unwrap_or(false);
        sessions.push(LiveSession {
            target: SlotTarget::Application { exe, name: display },
            instance_id: instance,
            volume: scalar_to_percent(volume),
            muted,
        });
    }
    sessions
}

unsafe fn set_app_on_device(
    device: &IMMDevice,
    exe: &str,
    scalar: f32,
    muted: bool,
) -> Result<usize, AudioError> {
    let manager: IAudioSessionManager2 = match device.Activate(CLSCTX_ALL, None) {
        Ok(manager) => manager,
        Err(_) => return Ok(0),
    };
    let enumerator = match manager.GetSessionEnumerator() {
        Ok(enumerator) => enumerator,
        Err(_) => return Ok(0),
    };
    let count = enumerator.GetCount().unwrap_or(0);
    let mut touched = 0usize;
    for index in 0..count {
        let Ok(control) = enumerator.GetSession(index) else {
            continue;
        };
        let Ok(control2): Result<IAudioSessionControl2, _> = control.cast() else {
            continue;
        };
        let Ok(pid) = control2.GetProcessId() else {
            continue;
        };
        let Some(name) = process_exe(pid) else {
            continue;
        };
        if !exe_names_match(&name, exe) {
            continue;
        }
        let Ok(simple): Result<ISimpleAudioVolume, _> = control.cast() else {
            continue;
        };
        simple
            .SetMasterVolume(scalar, std::ptr::null::<GUID>())
            .map_err(win_err)?;
        simple
            .SetMute(BOOL::from(muted), std::ptr::null::<GUID>())
            .map_err(win_err)?;
        touched += 1;
    }
    Ok(touched)
}

unsafe fn device_id(device: &IMMDevice) -> Option<String> {
    let ptr = device.GetId().ok()?;
    let id = pwstr_string(ptr);
    CoTaskMemFree(Some(ptr.0 as *const _));
    if id.is_empty() {
        None
    } else {
        Some(id)
    }
}

unsafe fn friendly_name(device: &IMMDevice) -> Option<String> {
    let store: IPropertyStore = device.OpenPropertyStore(STGM_READ).ok()?;
    let value = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
    let name = value.to_string();
    let name = name.trim().to_string();
    if name.is_empty() {
        None
    } else {
        Some(name)
    }
}

unsafe fn process_exe(pid: u32) -> Option<String> {
    let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    let queried = QueryFullProcessImageNameW(
        handle,
        PROCESS_NAME_WIN32,
        PWSTR(buf.as_mut_ptr()),
        &mut len,
    );
    let _ = CloseHandle(handle);
    queried.ok()?;
    let path = String::from_utf16_lossy(&buf[..len as usize]);
    let file = path.rsplit(['\\', '/']).next().unwrap_or(path.as_str());
    if file.is_empty() {
        None
    } else {
        Some(file.to_string())
    }
}

fn take_pwstr(value: Option<PWSTR>) -> Option<String> {
    let ptr = value?;
    let text = unsafe { pwstr_string(ptr) };
    unsafe { CoTaskMemFree(Some(ptr.0 as *const _)) };
    if text.trim().is_empty() {
        None
    } else {
        Some(text)
    }
}

unsafe fn pwstr_string(ptr: PWSTR) -> String {
    if ptr.0.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    while *ptr.0.add(len) != 0 {
        len += 1;
        if len > 4096 {
            break;
        }
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(ptr.0, len))
}

fn scalar_to_percent(scalar: f32) -> u8 {
    (scalar.clamp(0.0, 1.0) * 100.0).round() as u8
}

fn win_err(err: windows::core::Error) -> AudioError {
    AudioError::new(err.to_string())
}

#[cfg(test)]
mod tests {
    use super::ensure_sta;

    /// winit panics if `OleInitialize` returns `RPC_E_CHANGED_MODE`. That
    /// happens when this thread was put in the MTA first. Run on a fresh
    /// thread so the test runner's own COM state cannot hide the bug.
    #[test]
    fn sta_init_allows_ole_initialize() {
        let allowed = std::thread::spawn(|| {
            ensure_sta().expect("STA COM init");
            unsafe {
                let ole = windows::Win32::System::Ole::OleInitialize(None);
                let ok = ole.is_ok();
                if ok {
                    windows::Win32::System::Ole::OleUninitialize();
                }
                ok
            }
        })
        .join()
        .expect("COM thread");
        assert!(
            allowed,
            "OleInitialize failed after ensure_sta; the UI thread must not be MTA"
        );
    }
}
