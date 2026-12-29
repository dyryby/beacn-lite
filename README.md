<p align="center">
  <img src="assets/beacn-lite-icon.png" alt="Beacn Lite" width="160">
</p>

# Beacn Lite

A lightweight Windows app for the **Beacn Mix** and **Beacn Mix Create**. It is a small Rust replacement for the official Beacn Mix / Mix Create software.

Beacn Lite is an unofficial project. It is not affiliated with, endorsed by, or supported by Beacn.

## Why it exists

The official app is heavy, it crashes, and it resets configs. Beacn Lite stays in the tray, changes volume when you turn a dial, and writes your assignments to disk so they are still there after a restart.

## Features

- **Per-dial app volume** on Windows, through WASAPI. Point a dial at an app, a playback device, or the system volume.
- **Several apps on one dial.** They share a single level. Turning the dial, or pressing it to mute, applies to every app on that dial.
- **Screen layouts** on the mixer display:
  - **Now Playing** shows a color bar, your image, the name, and the level, plus a bar for whatever Windows says is playing.
  - **Big Picture** fills the screen with one picture. Names and volumes sit on top.
  - **Banner** gives each dial a tall picture. Without one, that dial's own image is used. With neither, the column stays plain.
- **Your own images.** There are no built-in dial pictures. Open a dial’s **Edit** panel, press **Choose image**, and pick a PNG or JPG.
  - Now Playing: **152×152**. A **32×32** picture stays sharp.
  - Big Picture: **800×480**.
  - Banner: **200×384**.
- **Dim and sleep timers.** Dim the screen after a while, or turn it off. Touch a knob to bring it back. Each timer can be set to Never.
- **Tray icon.** Closing the window leaves Beacn Lite running. Open it again from the tray, or quit from the tray menu.
- **Start on login.** Tick **Start on login** on the Settings tab. Put the exe somewhere permanent first, because Windows remembers that path.
- **Configs persist** in `%APPDATA%\BeacnLite`. Your dials are saved in `config.json` there, which is normally `C:\Users\<you>\AppData\Roaming\BeacnLite\config.json`.

## Download and install

1. On the [Releases](https://github.com/dyryby/beacn-lite/releases) page, download `beacn-lite-windows.zip` from the latest release.
2. Unzip it. You get `beacn-lite.exe`, this README, and the license. There is no installer.
3. Move the folder somewhere you will keep, such as `Documents\BeacnLite`, then run `beacn-lite.exe`.
4. Quit the official Beacn app, and turn off its start-with-Windows option, so it does not take the mixer back.
5. Windows SmartScreen may say "Windows protected your PC". This exe is not signed. Choose **More info**, then **Run anyway**, if you trust this download.

Plug the Mix or Mix Create in before you assign dials. The first launch with no saved file keeps the volumes Windows already has.

If the window says it cannot open the mixer, the official app is still running, or Windows is using Beacn's driver on the control interface. That interface needs [WinUSB](https://github.com/pbatard/libwdi/wiki/Zadig). Switching the driver can stop the official app from seeing the mixer until you change it back.

## Build from source

Install [rustup](https://rustup.rs/) (leave the default MSVC toolchain selected) and the [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with the **Desktop development with C++** workload. Then:

```bat
git clone https://github.com/dyryby/beacn-lite.git
cd beacn-lite
cargo build --release
```

The program is `target\release\beacn-lite.exe`.

## Credits

The USB protocol is based on [beacn-lib](https://github.com/beacn-on-linux/beacn-lib) by Craig McLure, which is MIT licensed. Beacn Lite does not copy that project's source. It is a separate implementation of the published byte layouts. Details are in `NOTICE`.

## License

[MIT](LICENSE). Copyright (c) 2026 Dylan Byler. See also `NOTICE`.
