// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 Ivan Panayotov <panayotovip@duck.com>

use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use crate::config::Config;
use crate::sensor::SensorData;

pub struct Writer {
    runtime_dir: String,
    temperature_unit: String,
    decimal_places: u8,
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

    pub fn cleanup(&self) -> Result<(), String> {
        if Path::new(&self.runtime_dir).exists() {
            fs::remove_dir_all(&self.runtime_dir)
                .map_err(|e| format!("Failed to cleanup {}: {}", self.runtime_dir, e))?;
            log::info!("Cleaned up runtime directory");
        }
        Ok(())
    }
}
