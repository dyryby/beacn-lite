//! Beacn Lite entry point.

use beacn_lite::audio::{self, MockAudio, UnavailableAudio};
use beacn_lite::config;
use beacn_lite::engine::Engine;
use beacn_lite::protocol::{DeviceModel, FirmwareVersion};
use beacn_lite::ui::{self, BeacnApp};
use beacn_lite::usb::{ConnectedDevice, UsbHandle};
use log::{LevelFilter, Log, Metadata, Record};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

fn main() {
    let args = match Args::parse(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(2);
        }
    };
    if args.help {
        println!("{}", Args::help());
        return;
    }
    init_log(args.verbose);
    log::info!("Beacn Lite {}", env!("CARGO_PKG_VERSION"));

    let path = if let Some(path) = args.config.clone() {
        path
    } else if args.demo {
        let dir = std::env::temp_dir().join("beacn-lite-demo");
        let _ = fs::create_dir_all(&dir);
        dir.join("config.json")
    } else {
        config::default_config_path()
    };
    if args.demo {
        log::info!("demo config at {}", path.display());
    }
    let audio: Box<dyn audio::AudioBackend> = if args.demo {
        Box::new(MockAudio::demo())
    } else {
        match audio::system_backend() {
            Ok(backend) => backend,
            Err(err) => {
                log::warn!("{err}");
                Box::new(UnavailableAudio {
                    reason: err.to_string(),
                })
            }
        }
    };

    let mut engine = match Engine::open(&path, audio) {
        Ok(engine) => engine,
        Err(err) => {
            eprintln!("could not load config: {err}");
            std::process::exit(1);
        }
    };
    if !args.demo && engine.config.settings.start_on_login && !engine.read_only() {
        if let Err(err) = beacn_lite::autostart::set_enabled(true) {
            engine.config_note = Some(format!("Start on login could not be refreshed: {err}"));
        }
    }

    let usb = if args.demo {
        engine.attach_device(ConnectedDevice {
            model: DeviceModel::MixCreate,
            serial: "DEMO".into(),
            firmware: FirmwareVersion {
                major: 0,
                minor: 0,
                patch: 0,
                build: 0,
            },
            product_name: "Demo".into(),
            location: "simulator".into(),
            notify_mode: false,
        });
        UsbHandle::idle()
    } else {
        UsbHandle::spawn()
    };

    let app = BeacnApp::new(engine, usb, args.demo);
    if let Err(err) = ui::run(app) {
        eprintln!("window failed: {err}");
        std::process::exit(1);
    }
}

struct Args {
    demo: bool,
    verbose: bool,
    help: bool,
    config: Option<PathBuf>,
}

impl Args {
    fn help() -> &'static str {
        "Beacn Lite — lightweight controller for the Beacn Mix and Mix Create\n\n\
         Usage: beacn-lite [--demo] [--verbose] [--config PATH]\n\n\
         --demo       Run with a fake mixer and fake audio sessions\n\
         --config     Use this config file instead of the default location\n\
         --verbose    Also print logs to the terminal\n\
         --help       Show this text"
    }

    fn parse(args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut parsed = Self {
            demo: false,
            verbose: false,
            help: false,
            config: None,
        };
        let mut args = args.peekable();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--demo" => parsed.demo = true,
                "--verbose" | "-v" => parsed.verbose = true,
                "--help" | "-h" => parsed.help = true,
                "--config" => {
                    let path = args
                        .next()
                        .ok_or_else(|| "--config needs a file path".to_string())?;
                    parsed.config = Some(PathBuf::from(path));
                }
                other if other.starts_with('-') => {
                    return Err(format!("unknown argument {other}\n\n{}", Self::help()));
                }
                other => return Err(format!("unexpected argument {other}\n\n{}", Self::help())),
            }
        }
        Ok(parsed)
    }
}

struct FileLogger {
    file: Mutex<File>,
    verbose: bool,
}

impl Log for FileLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= LevelFilter::Info || self.verbose
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = format!(
            "{} {:<5} {}\n",
            humantime_lite(std::time::SystemTime::now()),
            record.level(),
            record.args()
        );
        if self.verbose || record.level() <= log::Level::Warn {
            eprint!("{line}");
        }
        if let Ok(mut file) = self.file.lock() {
            let _ = file.write_all(line.as_bytes());
        }
    }

    fn flush(&self) {
        if let Ok(mut file) = self.file.lock() {
            let _ = file.flush();
        }
    }
}

fn init_log(verbose: bool) {
    let dir = config::config_dir();
    let _ = fs::create_dir_all(&dir);
    let path = dir.join("beacn-lite.log");
    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() > 512 * 1024 {
            let _ = fs::rename(&path, dir.join("beacn-lite.log.1"));
        }
    }
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .expect("log file");
    let logger = Box::new(FileLogger {
        file: Mutex::new(file),
        verbose,
    });
    let _ = log::set_boxed_logger(logger);
    log::set_max_level(if verbose {
        LevelFilter::Debug
    } else {
        LevelFilter::Info
    });
}

fn humantime_lite(time: std::time::SystemTime) -> String {
    let secs = time
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("{secs}")
}
