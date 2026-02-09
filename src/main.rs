// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 Ivan Panayotov <panayotovip@duck.com>

mod config;
mod device;
mod sensor;
mod writer;
mod status;

use config::Config;
use device::Device;
use writer::Writer;
use status::DaemonStatusWriter;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::io::{Read, Write};
use serde::Deserialize;
use std::fs;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};
use log::LevelFilter;
use std::env;

const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Deserialize)]
struct ControlMessage {
    action: String,
    payload: Option<ConfigUpdate>,
}

#[derive(Debug, Deserialize)]
struct ConfigUpdate {
    update_interval: f64,
    temperature_unit: String,
    decimal_places: u8,
    runtime_dir: String,
    device: String,
    log_level: String,
}

#[derive(Debug, serde::Serialize)]
struct ControlResponse {
    ok: bool,
    message: String,
}

enum ControlCommand {
    Restart,
}

/// Конвертира string към LevelFilter за логването
fn parse_log_level(level: &str) -> LevelFilter {
    match level.to_lowercase().as_str() {
        "error" => LevelFilter::Error,
        "warn" => LevelFilter::Warn,
        "info" => LevelFilter::Info,
        "debug" => LevelFilter::Debug,
        "trace" => LevelFilter::Trace,
        _ => LevelFilter::Error,
    }
}

/// Настройва логването: stdout с journal_level
fn setup_logging(config: &Config) -> Result<(), fern::InitError> {
    let journal_level = parse_log_level(&config.log_level);
    
    let mut base_config = fern::Dispatch::new()
        .format(|out, message, record| {
            out.finish(format_args!(
                "[{} {:5}] {}",
                chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
                record.level(),
                message
            ))
        });

    // Stdout logger с ниво от конфига
    base_config = base_config.chain(
        fern::Dispatch::new()
            .level(journal_level)
            .chain(std::io::stdout())
    );

    base_config.apply()?;
    Ok(())
}

fn start_control_server(runtime_dir: String, tx: Sender<ControlCommand>) -> Result<(), String> {
    fs::create_dir_all(&runtime_dir)
        .map_err(|e| format!("Failed to create runtime dir {}: {}", runtime_dir, e))?;
    let socket_path = format!("{}/control.sock", runtime_dir);
    if Path::new(&socket_path).exists() {
        fs::remove_file(&socket_path)
            .map_err(|e| format!("Failed to remove existing socket {}: {}", socket_path, e))?;
    }

    let listener = UnixListener::bind(&socket_path)
        .map_err(|e| format!("Failed to bind control socket {}: {}", socket_path, e))?;
    fs::set_permissions(&socket_path, fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("Failed to set permissions for {}: {}", socket_path, e))?;

    thread::spawn(move || {
        for stream in listener.incoming() {
            match stream {
                Ok(mut stream) => {
                    if let Err(err) = handle_control_stream(&mut stream, &tx) {
                        log::warn!("Control socket error: {}", err);
                    }
                }
                Err(err) => {
                    log::warn!("Control socket accept error: {}", err);
                }
            }
        }
    });

    Ok(())
}

fn handle_control_stream(stream: &mut std::os::unix::net::UnixStream, tx: &Sender<ControlCommand>) -> Result<(), String> {
    let mut buf = String::new();
    stream.read_to_string(&mut buf)
        .map_err(|e| format!("Failed to read control socket: {}", e))?;

    let message: ControlMessage = serde_json::from_str(&buf)
        .map_err(|e| format!("Invalid control message: {}", e))?;

    let response = match message.action.as_str() {
        "apply_config" => {
            if let Some(payload) = message.payload {
                match validate_config_update(&payload) {
                    Ok(_) => match apply_config_update(payload) {
                        Ok(_) => {
                            tx.send(ControlCommand::Restart)
                                .map_err(|e| format!("Failed to send control command: {}", e))?;
                            ControlResponse { ok: true, message: "Config applied, restarting daemon".to_string() }
                        }
                        Err(err) => ControlResponse { ok: false, message: err },
                    },
                    Err(err) => ControlResponse { ok: false, message: err },
                }
            } else {
                ControlResponse { ok: false, message: "Missing payload".to_string() }
            }
        }
        "restart" => {
            tx.send(ControlCommand::Restart)
                .map_err(|e| format!("Failed to send control command: {}", e))?;
            ControlResponse { ok: true, message: "Restarting daemon".to_string() }
        }
        _ => ControlResponse { ok: false, message: "Unknown action".to_string() },
    };

    let response_json = serde_json::to_string(&response)
        .map_err(|e| format!("Failed to serialize response: {}", e))?;
    stream.write_all(response_json.as_bytes())
        .map_err(|e| format!("Failed to write control response: {}", e))?;

    Ok(())
}

fn validate_config_update(update: &ConfigUpdate) -> Result<(), String> {
    if update.update_interval <= 0.0 {
        return Err("Update interval must be greater than 0".to_string());
    }
    let unit = update.temperature_unit.to_uppercase();
    if unit != "C" && unit != "F" {
        return Err("Temperature unit must be C or F".to_string());
    }
    let level = update.log_level.to_lowercase();
    if !["error", "warn", "info", "debug", "trace"].contains(&level.as_str()) {
        return Err("Log level must be error, warn, info, debug, or trace".to_string());
    }
    Ok(())
}

fn apply_config_update(update: ConfigUpdate) -> Result<(), String> {
    let config = Config {
        update_interval: update.update_interval,
        temperature_unit: update.temperature_unit,
        decimal_places: update.decimal_places,
        runtime_dir: update.runtime_dir,
        device: update.device,
        log_level: update.log_level,
    };

    config.save()
        .map_err(|e| format!("Failed to write config: {}", e))?;
    Ok(())
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() > 1 {
        match args[1].as_str() {
            "--version" | "-v" => {
                println!("wireview-daemon {}", VERSION);
                return;
            }
            "--help" | "-h" => {
                println!("wireview-daemon {}", VERSION);
                println!("Usage: wireview-daemon");
                println!("  --version, -v   Show version");
                println!("  --help, -h      Show this help");
                return;
            }
            _ => {}
        }
    }
    // Зареждане на конфигурацията първо (нужна за логването)
    let config = Config::load();
    
    // Инициализация на логването от конфига
    if let Err(e) = setup_logging(&config) {
        eprintln!("Failed to initialize logging: {}", e);
    }

    log::info!("wireview-daemon starting");
    log::debug!("Config: {:?}", config);

    // Signal handling за graceful shutdown
    let running = Arc::new(AtomicBool::new(true));
    let r = running.clone();
    
    signal_hook::flag::register_conditional_default(
        signal_hook::consts::SIGTERM,
        Arc::clone(&r),
    ).ok();
    
    signal_hook::flag::register_conditional_default(
        signal_hook::consts::SIGINT, 
        Arc::clone(&r),
    ).ok();

    // Отваряне на устройството
    let mut device = match Device::open(&config.device) {
        Ok(d) => d,
        Err(e) => {
            log::error!("Failed to open device: {}", e);
            std::process::exit(1);
        }
    };

    // Създаване на writer-а
    let writer = match Writer::new(&config) {
        Ok(w) => w,
        Err(e) => {
            log::error!("Failed to initialize writer: {}", e);
            std::process::exit(1);
        }
    };

    let status_writer = match DaemonStatusWriter::new(&config.runtime_dir, VERSION, &config) {
        Ok(w) => w,
        Err(e) => {
            log::error!("Failed to initialize status writer: {}", e);
            std::process::exit(1);
        }
    };

    let (control_tx, control_rx) = mpsc::channel();
    if let Err(e) = start_control_server(config.runtime_dir.clone(), control_tx) {
        log::error!("Failed to start control server: {}", e);
    }

    log::info!("Daemon started, update interval: {:.3}s", config.update_interval);

    // Главен цикъл - чете сензори и пише във файлове
    let mut restart_requested = false;
    let mut last_energy_tick: Option<Instant> = None;
    let mut session_energy_wh = 0.0;
    while running.load(Ordering::Relaxed) {
        while let Ok(cmd) = control_rx.try_recv() {
            match cmd {
                ControlCommand::Restart => {
                    restart_requested = true;
                    running.store(false, Ordering::Relaxed);
                }
            }
        }

        match device.read_sensors() {
            Ok(data) => {
                let now = Instant::now();
                if let Some(prev) = last_energy_tick {
                    let dt = now.duration_since(prev).as_secs_f64();
                    session_energy_wh += data.total.power * dt / 3600.0;
                }
                last_energy_tick = Some(now);
                if let Err(e) = writer.write(&data) {
                    log::error!("Failed to write sensor data: {}", e);
                }
            }
            Err(e) => {
                log::error!("Failed to read sensors: {}", e);
            }
        }

        if let Err(e) = status_writer.write_status(&config, session_energy_wh) {
            log::warn!("Failed to write daemon status: {}", e);
        }

        thread::sleep(Duration::from_secs_f64(config.update_interval));
    }

    // Cleanup при изход
    log::info!("Shutting down...");
    if let Err(e) = writer.cleanup() {
        log::error!("Cleanup error: {}", e);
    }
    let socket_path = format!("{}/control.sock", config.runtime_dir);
    if Path::new(&socket_path).exists() {
        if let Err(e) = fs::remove_file(&socket_path) {
            log::warn!("Failed to remove control socket {}: {}", socket_path, e);
        }
    }
    log::info!("Daemon stopped");

    if restart_requested {
        std::process::exit(1);
    }
}
