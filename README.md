# Beacn Lite

A small, tray-resident replacement for the official Beacn desktop app, starting with the **Beacn Mix** and **Beacn Mix Create**. It reads the knobs and buttons over USB, sets per-app and per-device volume on Windows, and writes the assignments to disk so they survive restarts.

It is not affiliated with Beacn. The USB byte layout is an independent implementation of the protocol published by [beacn-lib](https://github.com/beacn-on-linux/beacn-lib) (MIT, Craig McLure / the GoXLR-utility community). See `NOTICE`.

## Stack

- **Rust** (1.85 or newer). One static binary, no runtime, no Electron.
- **nusb** for the mixer. WinUSB on Windows, usbfs on Linux. No libusb.
- **WASAPI / Core Audio** on Windows for the system master, a specific output device, and per-application sessions.
- **egui** for the assignment window. On Windows the same process also installs a system-tray icon.

The USB transport, the audio backend, and the dial-to-slot rules are separate. Unit tests drive a scripted USB device and a fake audio backend, so the mapping and the config format can be checked without hardware.

## What works

- Finds a Beacn Mix (`33ae:0004`) or Mix Create (`33ae:0007`). Same control protocol; the product id picks the profile.
- Claims interface 0, alternate setting 1, interrupt OUT `0x03` / IN `0x83`.
- Identity probe, then either notification reads (firmware ≤ 1.2.0.80) or polled reads (newer firmware).
- Dial turns change a slot by a configurable percent per detent, clamped to 0–100. Turning a muted slot up unmutes it.
- Pressing a dial toggles mute for every app on that dial. The release is ignored, so a hold does not toggle twice.
- One dial can control several targets at once (Spotify and Firefox, for example). The dial has a single level. Turning it sets every member to that same number. Mute does the same. The first app you put on an empty dial adopts that app's current volume. Apps you add afterwards jump to the dial's current number; the ones already there stay put until you turn the knob. On a later launch, a saved dial pushes its saved number onto every member, so apps that had drifted apart meet again at that number.
- Mix Create page-left / page-right move between groups of four slots. The same paging is in the window, which is how a Mix (no page buttons) reaches slots 5+.
- Knob LEDs: slot color, dim red while muted, dim gray when unassigned.
- Screen layout is chosen in the window and saved. **Now Playing** is the default: color bar, icon, centered name, and level, plus a full-width song bar above the level meters. The bar uses Windows’ own media info for whichever app is playing (no Spotify login). It checks about every two seconds. A title that fits stays still. A longer one waits about two seconds, then scrolls left at about 24 pixels a second, pausing at the end before it loops. Only those moving frames are sent, about four a second, because each one is a full picture. Scrolling does not keep the screen from dimming or turning off. When nothing is playing, the same bar stays put and shows a dim note with “Nothing playing”. An older config that still says `classic` loads as Now Playing and keeps the rest of the file. **Big Picture** fills the panel with one picture (800×480, cropped from the center) and draws the four names and volumes on top. **Banner** gives each dial a tall picture, 200×384, cropped from the center so it fills the column under the color bar. The name and volume sit in a strip at the bottom. If you skip a picture, that dial’s icon is scaled up sharp. Each Now Playing picture is a 152×152 square, the same width as that dial's color bar. A 32×32 pixel icon is scaled up with hard edges and centered in the square. A larger photo is cropped from the center to fill it. Track text uses a plain " - " between artist and title. Dashes, curly quotes, and ellipses are turned into ASCII, and symbols the pixel font cannot draw are left out. The Screen section shows the matching size next to the layout and next to each Choose image button.
- The Mix has no knob lights. The window does not ask for knob brightness, and the app does not send that command. An older config that still contains `button_brightness` loads normally and keeps every other setting. Per-dial color commands are still sent, because a Mix Create uses those lights and a Mix simply ignores them.
- **Dim screen after** and **Turn screen off after** are timers in this app. The mixer can set backlight brightness from 1 to 100 and can blank the panel, but it has no dim timer or sleep timer of its own. Dim means brightness 1. Off blanks the screen. Never on either setting skips that step, so both set to Never leaves the panel at the brightness you chose. Touch a knob to bring the brightness back. Redrawing the screen does not reset the timer.
- Targets: system master, a specific output device, or an application matched by executable name (`chrome.exe`, not a session id that dies on reboot).
- A saved level is pushed when the app starts and again when a new playback session for that executable appears. Apps that are not playing yet keep the assignment until they do.
- First launch with no config file adopts the current Windows levels instead of forcing the defaults.
- Config is JSON, written via a temp file in the same directory and renamed into place. A crash mid-replace keeps the previous file. A corrupt file is moved aside (`config.json.corrupt-<timestamp>`) and replaced with defaults. A newer config version is left untouched.
- Unplug/replug: the USB thread exits the session, reports it, and tries again. The window stays up.
- Optional start on login (Windows Run key, or an XDG autostart file on Linux).
- `--demo` runs the window against a fake mixer and fake sessions so you can try the UI with nothing plugged in.

## What is stubbed

- **Audience Mix and Audience 1–4 buttons.** The protocol decodes them. Nothing is assigned to them yet. Official Beacn uses these for submix routing through its own virtual audio devices; this app does not install a virtual-audio driver.
- **Hold-a-dial to switch outputs.** A press is mute. Hold timing is not implemented.
- **Linux volume.** The window, config, autostart file, and USB session run on Linux (useful for a Fedora machine and for tests). Changing PipeWire/Pulse volume is not implemented. The window says so.
- **Beacn Mic and Studio.** Different protocol (DSP, not knobs). Not in this build.
- **More than one mixer at a time.** The first Mix or Mix Create wins.
- **Metering, EQ, lighting scenes, and the official virtual devices** (Game, Chat, …). Out of scope.
- **Pixel-perfect official screen UI.** The panel gets a plain status frame, not the stock Beacn artwork.
- **Tray icon on Linux.** The tray is Windows-only. On Linux, close the window to quit. The process is still one binary.

## Needs a real mixer

Nothing in this repo was run against hardware. Before trusting it next to the official app, check:

1. Close the official Beacn app. It holds the USB interface.
2. The device enumerates as `33ae:0004` or `33ae:0007`, and interface 0 exposes interrupt endpoints `0x03` and `0x83`.
3. On Windows, opening the device requires the **WinUSB** driver (or the composite parent `usbccgp` with WinUSB on the control interface). nusb cannot use a custom Beacn kernel driver. If open fails with "incompatible driver", use [Zadig](https://zadig.akeo.ie/) or an INF to bind **WinUSB** to the vendor interface only. That can stop the official app from seeing the mixer until you restore its driver. Confirm which interface is the control interface before changing anything; do not replace the USB audio interface.
4. Identity, firmware string, and whether the unit is in poll mode or notify mode (the window shows this).
5. One detent is a ±1 delta. If a click jumps too far, lower "percent per detent".
6. Mute LEDs and the status JPEG. Sending a JPEG and killing the process mid-transfer can lock the panel firmware until you power-cycle it. Quit from the tray or the Quit button; don't kill the process while the screen is updating.
7. Per-app volume hits every WASAPI session whose process name matches. A browser can have several. Device volume is the endpoint master, not a single application's stream.
8. Replug the cable while a level is on screen and confirm the app reattaches without exiting.

## Build and run on Windows

Install [rustup](https://rustup.rs/) (the MSVC toolchain, which is the rustup default) and the Visual Studio Build Tools. Then:

```bat
git clone <this-repo>
cd <this-repo>
cargo build --release
target\release\beacn-lite.exe
```

WASAPI is initialized on the UI thread as a single-threaded COM apartment, before the window opens. That is the mode `winit` needs for `OleInitialize`. Do not call `CoInitializeEx(COINIT_MULTITHREADED)` on that thread; the window panics at startup with `RPC_E_CHANGED_MODE`. On Windows, `cargo test sta_init_allows_ole_initialize` checks this.

Try the window with no hardware first:

```bat
target\release\beacn-lite.exe --demo
```

Quit `--demo` before using the real mixer. Demo writes a throwaway config under the temp directory and does not touch `%APPDATA%\BeacnLite\config.json`.

Config and log for a normal run:

- `%APPDATA%\BeacnLite\config.json`
- `%APPDATA%\BeacnLite\beacn-lite.log`

"Start on login" writes `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\BeacnLite`. There is no installer. Copy the exe somewhere stable, then tick the box, so the registry points at a path that will still exist after a reboot.

Useful flags:

```bat
beacn-lite.exe --help
beacn-lite.exe --verbose
beacn-lite.exe --config D:\mixer\config.json
```

## Build on Linux (Fedora or this dev box)

Rust 1.85+ (`rustup`). Fedora packages for the window: a working OpenGL/X11 or Wayland stack. USB access needs the udev rule:

```bash
sudo cp packaging/50-beacn-lite.rules /etc/udev/rules.d/
sudo udevadm control --reload-rules && sudo udevadm trigger
```

Unplug and replug the mixer after that.

```bash
cargo test
cargo run -- --demo
cargo build --release
```

`cargo test` covers config atomicity, corrupt-file recovery, dial mapping, the USB codec against a scripted device, and the engine against a fake audio backend. It does not open USB.

## Layout

| Path | Role |
| --- | --- |
| `src/protocol.rs` | USB ids, input reports, outbound packets, JPEG chunking |
| `src/usb.rs` | `DeviceSession` trait, nusb opener, reconnect loop, scripted fake device |
| `src/mapping.rs` | Dial, mute, and page rules |
| `src/audio.rs` | Audio trait and the in-memory backend |
| `src/audio_win.rs` | WASAPI master, device, and per-app volume |
| `src/config.rs` | JSON load/save |
| `src/engine.rs` | Assignments, startup push/adopt, new-session follow |
| `src/display.rs` | 800×480 status JPEG |
| `src/ui.rs` | Assignment window and Windows tray |
| `src/autostart.rs` | Run key / XDG autostart |

## License

MIT. See `LICENSE` and `NOTICE`.
