// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 Ivan Panayotov <panayotovip@duck.com>

mod config;
mod device;
mod sensor;
mod writer;

use config::Config;
use device::Device;
use writer::Writer;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use log::LevelFilter;
use std::env;

const VERSION: &str = env!("CARGO_PKG_VERSION");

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

    log::info!("Daemon started, update interval: {}ms", config.update_interval);

    // Главен цикъл - чете сензори и пише във файлове
    while running.load(Ordering::Relaxed) {
        match device.read_sensors() {
            Ok(data) => {
                if let Err(e) = writer.write(&data) {
                    log::error!("Failed to write sensor data: {}", e);
                }
            }
            Err(e) => {
                log::error!("Failed to read sensors: {}", e);
            }
        }

        thread::sleep(Duration::from_millis(config.update_interval));
    }

    // Cleanup при изход
    log::info!("Shutting down...");
    if let Err(e) = writer.cleanup() {
        log::error!("Cleanup error: {}", e);
    }
    log::info!("Daemon stopped");
}
