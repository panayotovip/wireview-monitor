// Copyright (c) 2026 Ivan Panayotov <panayotovip@duck.com>

use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use chrono::Local;
use serde::Serialize;

use crate::config::Config;

#[derive(Serialize)]
struct DaemonStatusConfig {
    update_interval_s: f64,
    temperature_unit: String,
    decimal_places: u8,
    runtime_dir: String,
    device: String,
    log_level: String,
}

#[derive(Serialize)]
struct DaemonStatus {
    version: String,
    start_timestamp: u64,
    start_time_local: String,
    uptime_seconds: u64,
    uptime_human: String,
    energy_wh: f64,
    config: DaemonStatusConfig,
}

pub struct DaemonStatusWriter {
    runtime_dir: String,
    version: String,
    start_timestamp: u64,
    start_time_local: String,
    start_instant: Instant,
}

impl DaemonStatusWriter {
    pub fn new(runtime_dir: &str, version: &str, config: &Config) -> Result<Self, String> {
        let duration = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| format!("Failed to read system time: {}", e))?;
        let start_timestamp = duration.as_secs();
        let start_time_local = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();

        let writer = DaemonStatusWriter {
            runtime_dir: runtime_dir.to_string(),
            version: version.to_string(),
            start_timestamp,
            start_time_local,
            start_instant: Instant::now(),
        };

        writer.create_directories()?;
        writer.write_static_files()?;
        writer.write_config_files(config)?;
        writer.write_uptime_files(0)?;
        writer.write_daemon_json(config, 0, 0.0)?;

        Ok(writer)
    }

    pub fn write_status(&self, config: &Config, energy_wh: f64) -> Result<(), String> {
        let uptime_seconds = self.start_instant.elapsed().as_secs();
        self.write_uptime_files(uptime_seconds)?;
        self.write_daemon_json(config, uptime_seconds, energy_wh)?;
        Ok(())
    }

    fn create_directories(&self) -> Result<(), String> {
        let meta_dir = format!("{}/meta", self.runtime_dir);
        let config_dir = format!("{}/meta/config", self.runtime_dir);
        fs::create_dir_all(&meta_dir)
            .map_err(|e| format!("Failed to create directory {}: {}", meta_dir, e))?;
        fs::create_dir_all(&config_dir)
            .map_err(|e| format!("Failed to create directory {}: {}", config_dir, e))?;
        Ok(())
    }

    fn write_static_files(&self) -> Result<(), String> {
        self.write_value("meta/version", &self.version)?;
        self.write_value("meta/start_timestamp", &self.start_timestamp.to_string())?;
        self.write_value("meta/start_time_local", &self.start_time_local)?;
        Ok(())
    }

    fn write_config_files(&self, config: &Config) -> Result<(), String> {
        self.write_value("meta/config/update_interval_s", &format!("{:.3}", config.update_interval))?;
        self.write_value("meta/config/temperature_unit", &config.temperature_unit)?;
        self.write_value("meta/config/decimal_places", &config.decimal_places.to_string())?;
        self.write_value("meta/config/runtime_dir", &config.runtime_dir)?;
        self.write_value("meta/config/device", &config.device)?;
        self.write_value("meta/config/log_level", &config.log_level)?;
        Ok(())
    }

    fn write_uptime_files(&self, uptime_seconds: u64) -> Result<(), String> {
        self.write_value("meta/uptime_seconds", &uptime_seconds.to_string())?;
        self.write_value("meta/uptime_human", &format_uptime(uptime_seconds))?;
        Ok(())
    }

    fn write_daemon_json(&self, config: &Config, uptime_seconds: u64, energy_wh: f64) -> Result<(), String> {
        let status = DaemonStatus {
            version: self.version.clone(),
            start_timestamp: self.start_timestamp,
            start_time_local: self.start_time_local.clone(),
            uptime_seconds,
            uptime_human: format_uptime(uptime_seconds),
            energy_wh,
            config: DaemonStatusConfig {
                update_interval_s: config.update_interval,
                temperature_unit: config.temperature_unit.clone(),
                decimal_places: config.decimal_places,
                runtime_dir: config.runtime_dir.clone(),
                device: config.device.clone(),
                log_level: config.log_level.clone(),
            },
        };

        let status_json = serde_json::to_string(&status)
            .map_err(|e| format!("Failed to serialize daemon status: {}", e))?;
        let status_path = format!("{}/daemon.json", self.runtime_dir);
        let temp_path = format!("{}/daemon.json.tmp", self.runtime_dir);
        let mut file = File::create(&temp_path)
            .map_err(|e| format!("Failed to create {}: {}", temp_path, e))?;
        file.write_all(status_json.as_bytes())
            .map_err(|e| format!("Failed to write {}: {}", temp_path, e))?;
        file.write_all(b"\n")
            .map_err(|e| format!("Failed to write {}: {}", temp_path, e))?;
        fs::rename(&temp_path, &status_path)
            .map_err(|e| format!("Failed to rename {}: {}", status_path, e))?;
        Ok(())
    }

    fn write_value(&self, relative_path: &str, content: &str) -> Result<(), String> {
        let path = format!("{}/{}", self.runtime_dir, relative_path);
        if let Some(parent) = Path::new(&path).parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create directory {:?}: {}", parent, e))?;
        }
        let mut file = File::create(&path)
            .map_err(|e| format!("Failed to create {}: {}", path, e))?;
        writeln!(file, "{}", content)
            .map_err(|e| format!("Failed to write {}: {}", path, e))?;
        Ok(())
    }
}

fn format_uptime(uptime_seconds: u64) -> String {
    let hours = uptime_seconds / 3600;
    let minutes = (uptime_seconds % 3600) / 60;
    let seconds = uptime_seconds % 60;
    format!("{:02}:{:02}:{:02}", hours, minutes, seconds)
}
