// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 Ivan Panayotov <panayotovip@duck.com>

use serde::Deserialize;
use std::fs;
use std::path::Path;

const DEFAULT_CONFIG_PATH: &str = "/etc/wireview-pro-2-gpu.conf";

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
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

    #[serde(default)]
    pub user_log_file: Option<String>,

    #[serde(default = "default_user_log_file_level")]
    pub user_log_file_level: String,
}

fn default_update_interval() -> u64 { 500 }
fn default_temperature_unit() -> String { "C".to_string() }
fn default_decimal_places() -> u8 { 1 }
fn default_runtime_dir() -> String { "/run/wireview-pro-2-gpu".to_string() }
fn default_device() -> String { "auto".to_string() }
fn default_log_level() -> String { "error".to_string() }
fn default_user_log_file_level() -> String { "debug".to_string() }

impl Default for Config {
    fn default() -> Self {
        Config {
            update_interval: default_update_interval(),
            temperature_unit: default_temperature_unit(),
            decimal_places: default_decimal_places(),
            runtime_dir: default_runtime_dir(),
            device: default_device(),
            log_level: default_log_level(),
            user_log_file: None,
            user_log_file_level: default_user_log_file_level(),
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
            log::info!("Config file not found at {:?}, using defaults", path);
            return Config::default();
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
