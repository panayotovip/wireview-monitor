// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 Ivan Panayotov <panayotovip@duck.com>

use serde::Deserialize;
use std::fs;
use std::path::Path;

const DEFAULT_CONFIG_PATH: &str = "/etc/wireview-monitor/config.conf";
const DEFAULT_CONFIG_TEMPLATE: &str = r#"# wireview-monitor daemon configuration file
# Location: /etc/wireview-monitor/config.conf

# Update interval in milliseconds
update_interval = 500

# Temperature unit: "C" or "F"
temperature_unit = "C"

# Decimal places for values
# Examples:
#   1 = "32.5 °C", "10.3 W"
#   2 = "32.54 °C", "10.32 W"
#   3 = "32.536 °C", "10.321 W"
decimal_places = 2

# Runtime directory path (RAM)
runtime_dir = "/run/wireview-monitor"

# Device: auto or specific path (e.g., /dev/ttyACM0)
device = "auto"

# Log level for systemd journal: error, warn, info, debug
log_level = "error"

"#;

#[derive(Debug, Deserialize)]

pub struct Config {
    #[serde(default = "default_update_interval")]
    pub update_interval: u64,

    #[serde(default = "default_temperature_unit")]
    pub temperature_unit: String,

    #[serde(default = "default_decimal_places")]
    pub decimal_places: u8,

    #[serde(default = "default_runtime_dir")]
    pub runtime_dir: String,

    #[serde(default = "default_device")]
    pub device: String,

    #[serde(default = "default_log_level")]
    pub log_level: String,

}

fn default_update_interval() -> u64 { 500 }
fn default_temperature_unit() -> String { "C".to_string() }
fn default_decimal_places() -> u8 { 2 }
fn default_runtime_dir() -> String { "/run/wireview-monitor".to_string() }
fn default_device() -> String { "auto".to_string() }
fn default_log_level() -> String { "error".to_string() }

impl Default for Config {
    fn default() -> Self {
        Config {
            update_interval: default_update_interval(),
            temperature_unit: default_temperature_unit(),
            decimal_places: default_decimal_places(),
            runtime_dir: default_runtime_dir(),
            device: default_device(),
            log_level: default_log_level(),
        }
    }
}

impl Config {
    pub fn load() -> Self {
        Self::load_from(DEFAULT_CONFIG_PATH)
    }

    pub fn load_from<P: AsRef<Path>>(path: P) -> Self {
        let path = path.as_ref();

        if !path.exists() {
            if let Err(e) = create_default_config(path) {
                log::warn!("Failed to create config file at {:?}: {}", path, e);
                log::info!("Using defaults");
                return Config::default();
            }
            match toml::from_str::<Config>(DEFAULT_CONFIG_TEMPLATE) {
                Ok(config) => {
                    log::info!("Created config file at {:?}", path);
                    return config;
                }
                Err(e) => {
                    log::warn!("Failed to parse default config template: {}, using defaults", e);
                    return Config::default();
                }
            }
        }

        match fs::read_to_string(path) {
            Ok(contents) => {
                match toml::from_str(&contents) {
                    Ok(config) => {
                        log::info!("Loaded config from {:?}", path);
                        config
                    }
                    Err(e) => {
                        log::warn!("Failed to parse config file: {}, using defaults", e);
                        Config::default()
                    }
                }
            }
            Err(e) => {
                log::warn!("Failed to read config file: {}, using defaults", e);
                Config::default()
            }
        }
    }
}

fn create_default_config(path: &Path) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, DEFAULT_CONFIG_TEMPLATE)
}
