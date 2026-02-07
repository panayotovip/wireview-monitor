// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 Ivan Panayotov <panayotovip@duck.com>

use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use crate::config::Config;
use crate::sensor::SensorData;

pub struct Writer {
    runtime_dir: String,
    temperature_unit: String,
    decimal_places: u8,
}

#[derive(Serialize)]
struct SnapshotTemperature {
    #[serde(rename = "in")]
    temp_in: f64,
    #[serde(rename = "out")]
    temp_out: f64,
    ts1: f64,
    ts2: f64,
    unit: String,
}

#[derive(Serialize)]
struct SnapshotPin {
    pin: u8,
    voltage: f64,
    current: f64,
    power: f64,
}

#[derive(Serialize)]
struct SnapshotTotal {
    voltage: f64,
    current: f64,
    power: f64,
}

#[derive(Serialize)]
struct Snapshot {
    timestamp_s: u64,
    timestamp_ms: u64,
    temperature: SnapshotTemperature,
    pins: Vec<SnapshotPin>,
    total: SnapshotTotal,
}

impl Writer {
    pub fn new(config: &Config) -> Result<Self, String> {
        let writer = Writer {
            runtime_dir: config.runtime_dir.clone(),
            temperature_unit: config.temperature_unit.clone(),
            decimal_places: config.decimal_places,
        };

        writer.create_directories()?;
        Ok(writer)
    }

    fn create_directories(&self) -> Result<(), String> {
        let dirs = [
            format!("{}/temperature", self.runtime_dir),
            format!("{}/pin1", self.runtime_dir),
            format!("{}/pin2", self.runtime_dir),
            format!("{}/pin3", self.runtime_dir),
            format!("{}/pin4", self.runtime_dir),
            format!("{}/pin5", self.runtime_dir),
            format!("{}/pin6", self.runtime_dir),
            format!("{}/total", self.runtime_dir),
        ];

        for dir in &dirs {
            fs::create_dir_all(dir)
                .map_err(|e| format!("Failed to create directory {}: {}", dir, e))?;
        }

        log::info!("Created runtime directories in {}", self.runtime_dir);
        Ok(())
    }

    pub fn write(&self, data: &SensorData) -> Result<(), String> {
        // Temperature
        self.write_file("temperature/in", &self.format_temp(data.temperature.t_in))?;
        self.write_file("temperature/out", &self.format_temp(data.temperature.t_out))?;
        self.write_file("temperature/ts1", &self.format_temp(data.temperature.ts1))?;
        self.write_file("temperature/ts2", &self.format_temp(data.temperature.ts2))?;

        // Per-pin data
        for (i, pin) in data.pins.iter().enumerate() {
            let pin_num = i + 1;
            self.write_file(&format!("pin{}/voltage", pin_num), &self.format_voltage(pin.voltage))?;
            self.write_file(&format!("pin{}/current", pin_num), &self.format_current(pin.current))?;
            self.write_file(&format!("pin{}/power", pin_num), &self.format_power(pin.power))?;
        }

        // Totals
        self.write_file("total/voltage", &self.format_voltage(data.total.voltage))?;
        self.write_file("total/current", &self.format_current(data.total.current))?;
        self.write_file("total/power", &self.format_power(data.total.power))?;

        self.write_snapshot(data)?;

        Ok(())
    }

    fn write_file(&self, relative_path: &str, content: &str) -> Result<(), String> {
        let path = format!("{}/{}", self.runtime_dir, relative_path);
        let mut file = File::create(&path)
            .map_err(|e| format!("Failed to create {}: {}", path, e))?;
        
        writeln!(file, "{}", content)
            .map_err(|e| format!("Failed to write to {}: {}", path, e))?;
        
        Ok(())
    }

    fn format_temp(&self, celsius: f64) -> String {
        let (value, unit) = if self.temperature_unit.to_uppercase() == "F" {
            (celsius * 9.0 / 5.0 + 32.0, "°F")
        } else {
            (celsius, "°C")
        };
        format!("{:.prec$} {}", value, unit, prec = self.decimal_places as usize)
    }

    fn format_voltage(&self, volts: f64) -> String {
        format!("{:.prec$} V", volts, prec = self.decimal_places as usize)
    }

    fn format_current(&self, amps: f64) -> String {
        format!("{:.prec$} A", amps, prec = self.decimal_places as usize)
    }

    fn format_power(&self, watts: f64) -> String {
        format!("{:.prec$} W", watts, prec = self.decimal_places as usize)
    }

    fn temp_to_unit_value(&self, celsius: f64) -> f64 {
        if self.temperature_unit.to_uppercase() == "F" {
            (celsius * 9.0 / 5.0) + 32.0
        } else {
            celsius
        }
    }

    fn write_snapshot(&self, data: &SensorData) -> Result<(), String> {
        let duration = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| format!("Failed to read system time: {}", e))?;

        let timestamp_s = duration.as_secs();
        let timestamp_ms = duration.as_millis() as u64;

        let unit = self.temperature_unit.to_uppercase();
        let temperature = SnapshotTemperature {
            temp_in: self.temp_to_unit_value(data.temperature.t_in),
            temp_out: self.temp_to_unit_value(data.temperature.t_out),
            ts1: self.temp_to_unit_value(data.temperature.ts1),
            ts2: self.temp_to_unit_value(data.temperature.ts2),
            unit,
        };

        let pins = data.pins.iter().enumerate().map(|(i, pin)| {
            SnapshotPin {
                pin: (i + 1) as u8,
                voltage: pin.voltage,
                current: pin.current,
                power: pin.power,
            }
        }).collect();

        let total = SnapshotTotal {
            voltage: data.total.voltage,
            current: data.total.current,
            power: data.total.power,
        };

        let snapshot = Snapshot {
            timestamp_s,
            timestamp_ms,
            temperature,
            pins,
            total,
        };

        let snapshot_json = serde_json::to_string(&snapshot)
            .map_err(|e| format!("Failed to serialize snapshot: {}", e))?;

        let snapshot_path = format!("{}/snapshot.json", self.runtime_dir);
        let temp_path = format!("{}/snapshot.json.tmp", self.runtime_dir);

        let mut file = File::create(&temp_path)
            .map_err(|e| format!("Failed to create {}: {}", temp_path, e))?;

        file.write_all(snapshot_json.as_bytes())
            .map_err(|e| format!("Failed to write {}: {}", temp_path, e))?;
        file.write_all(b"\n")
            .map_err(|e| format!("Failed to write {}: {}", temp_path, e))?;

        fs::rename(&temp_path, &snapshot_path)
            .map_err(|e| format!("Failed to rename {}: {}", snapshot_path, e))?;

        Ok(())
    }

    pub fn cleanup(&self) -> Result<(), String> {
        if Path::new(&self.runtime_dir).exists() {
            fs::remove_dir_all(&self.runtime_dir)
                .map_err(|e| format!("Failed to cleanup {}: {}", self.runtime_dir, e))?;
            log::info!("Cleaned up runtime directory");
        }
        Ok(())
    }
}
