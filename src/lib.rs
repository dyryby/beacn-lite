//! Beacn Lite: a small controller for the Beacn Mix and Mix Create.
//!
//! The USB wire format is reimplemented from the public, reverse-engineered
//! description in the MIT-licensed [`beacn-lib`](https://github.com/beacn-on-linux/beacn-lib)
//! project (Craig McLure / the GoXLR-utility community). This crate does not
//! copy that code. See `NOTICE`.

pub mod app_icons;
pub mod audio;
pub mod autostart;
pub mod config;
pub mod display;
pub mod engine;
pub mod icons;
pub mod mapping;
pub mod now_playing;
pub mod protocol;
pub mod ui;
pub mod usb;

pub use config::AppConfig;
pub use engine::Engine;
pub use protocol::DeviceModel;
