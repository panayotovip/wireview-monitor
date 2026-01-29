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

fn main() {
    // Initialize logging
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("info")
    ).init();

    log::info!("wireview-pro-2-gpu daemon starting");

    // Load configuration
    let config = Config::load();
    log::debug!("Config: {:?}", config);

    // Setup signal handling for graceful shutdown
    let running = Arc::new(AtomicBool::new(true));
    let r = running.clone();

    if let Err(e) = signal_hook::flag::register(signal_hook::consts::SIGTERM, Arc::clone(&r)) {
        log::error!("Failed to register SIGTERM handler: {}", e);
    }
    if let Err(e) = signal_hook::flag::register(signal_hook::consts::SIGINT, Arc::clone(&r)) {
        log::error!("Failed to register SIGINT handler: {}", e);
    }

    // Note: signal_hook::flag::register sets the flag to false when signal is received
    // We need the opposite behavior, so we'll check for !running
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

    // Open device
    let mut device = match Device::open(&config.device) {
        Ok(d) => d,
        Err(e) => {
            log::error!("Failed to open device: {}", e);
            std::process::exit(1);
        }
    };

    // Create writer
    let writer = match Writer::new(&config) {
        Ok(w) => w,
        Err(e) => {
            log::error!("Failed to initialize writer: {}", e);
            std::process::exit(1);
        }
    };

    log::info!("Daemon started, update interval: {}ms", config.update_interval);

    // Main loop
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

    // Cleanup on exit
    log::info!("Shutting down...");
    if let Err(e) = writer.cleanup() {
        log::error!("Cleanup error: {}", e);
    }

    log::info!("Daemon stopped");
}
