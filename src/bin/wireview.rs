// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 Ivan Panayotov <panayotovip@duck.com>

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;

use serde::{Deserialize, Serialize};
use unicode_width::UnicodeWidthChar;
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use ratatui::widgets::Paragraph;
use ratatui::text::Text;
use ansi_to_tui::IntoText;
use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use crossterm::terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen};
use crossterm::execute;

const DAEMON_CONFIG_PATH: &str = "/etc/wireview-monitor/config.conf";
const DEFAULT_RUNTIME_DIR: &str = "/run/wireview-monitor";
const DEFAULT_DECIMAL_PLACES: u8 = 1;
const VERSION: &str = "0.3.1";
const HISTORY_SECONDS: u64 = 180;

// ============================================================================
// Configuration - reads/writes ~/.config/wireview-monitor/config.conf
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CliConfig {
    #[serde(default = "default_interval")]
    interval: f64,
    
    #[serde(default = "default_per_pin_current_max")]
    per_pin_current_max: f64,
    
    #[serde(default = "default_alarm_power")]
    alarm_power: f64,

    #[serde(default = "default_alarm_current_diff")]
    alarm_current_diff: f64,

    #[serde(default = "default_alarm_temperature")]
    alarm_temperature: f64,

    #[serde(default = "default_alarm_beep_interval")]
    alarm_beep_interval: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DaemonSettings {
    #[serde(default = "default_update_interval_s")]
    update_interval: f64,

    #[serde(default = "default_temperature_unit")]
    temperature_unit: String,

    #[serde(default = "default_decimal_places")]
    decimal_places: u8,

    #[serde(default = "default_runtime_dir")]
    runtime_dir: String,

    #[serde(default = "default_device")]
    device: String,

    #[serde(default = "default_log_level")]
    log_level: String,
}
fn default_interval() -> f64 { 2.0 }
fn default_per_pin_current_max() -> f64 { 10.0 }
fn default_alarm_power() -> f64 { 660.0 }
fn default_alarm_current_diff() -> f64 { 4.0 }
fn default_alarm_temperature() -> f64 { 60.0 }
fn default_alarm_beep_interval() -> f64 { 20.0 }
fn default_decimal_places() -> u8 { DEFAULT_DECIMAL_PLACES }
fn default_runtime_dir() -> String { DEFAULT_RUNTIME_DIR.to_string() }
fn default_update_interval_s() -> f64 { 0.5 }
fn default_temperature_unit() -> String { "C".to_string() }
fn default_device() -> String { "auto".to_string() }
fn default_log_level() -> String { "error".to_string() }

impl Default for CliConfig {
    fn default() -> Self {
        CliConfig {
            interval: default_interval(),
            per_pin_current_max: default_per_pin_current_max(),
            alarm_power: default_alarm_power(),
            alarm_current_diff: default_alarm_current_diff(),
            alarm_temperature: default_alarm_temperature(),
            alarm_beep_interval: default_alarm_beep_interval(),
        }
    }
}

impl CliConfig {
    fn config_path() -> PathBuf {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
        PathBuf::from(home).join(".config").join("wireview-monitor").join("config.conf")
    }

    fn load() -> Self {
        let path = Self::config_path();
        
        if !path.exists() {
            let config = CliConfig::default();
            config.save();
            return config;
        }

        match fs::read_to_string(&path) {
            Ok(contents) => toml::from_str(&contents).unwrap_or_default(),
            Err(_) => CliConfig::default()
        }
    }

    fn save(&self) {
        let path = Self::config_path();
        
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).ok();
        }

        let content = format!(
            "# wireview-monitor configuration\n\n\
             # Refresh interval in seconds for live mode\n\
             interval = {}\n\n\
             # Maximum current scale per pin for bar and history graph (in Amps)\n\
             per_pin_current_max = {}\n\n\
             # Power alarm threshold in Watts\n\
             alarm_power = {}\n\n\
             # Current difference alarm threshold in Amps\n\
             alarm_current_diff = {}\n\n\
             # Temperature alarm threshold in current unit (default: 60°C or 140°F)\n\
             alarm_temperature = {}\n\n\
             # Alarm beep interval in seconds (terminal bell)\n\
             alarm_beep_interval = {}\n",
            self.interval, self.per_pin_current_max,
            self.alarm_power, self.alarm_current_diff, self.alarm_temperature,
            self.alarm_beep_interval
        );

        fs::write(&path, content).ok();
    }
}

impl DaemonSettings {
    fn load() -> Self {
        match fs::read_to_string(DAEMON_CONFIG_PATH) {
            Ok(contents) => toml::from_str(&contents).unwrap_or_else(|_| Self::default()),
            Err(_) => Self::default(),
        }
    }
}

impl Default for DaemonSettings {
    fn default() -> Self {
        DaemonSettings {
            update_interval: default_update_interval_s(),
            temperature_unit: default_temperature_unit(),
            decimal_places: default_decimal_places(),
            runtime_dir: default_runtime_dir(),
            device: default_device(),
            log_level: default_log_level(),
        }
    }
}

// ============================================================================
// Data Reading - reads values from /run/wireview-monitor/
// ============================================================================

fn format_number(value: f64, decimal_places: u8) -> String {
    format!("{:.prec$}", value, prec = decimal_places as usize)
}

fn format_value(value: f64, unit: &str, decimal_places: u8) -> String {
    format!("{} {}", format_number(value, decimal_places), unit)
}

fn format_energy(value_wh: f64, decimal_places: u8) -> String {
    let units = ["Wh", "kWh", "MWh", "GWh", "TWh"];
    let mut value = value_wh.max(0.0);
    let mut idx = 0;
    while value >= 1000.0 && idx < units.len() - 1 {
        value /= 1000.0;
        idx += 1;
    }
    format!("{} {}", format_number(value, decimal_places), units[idx])
}

fn celsius_to_fahrenheit(value: f64) -> f64 {
    (value * 9.0 / 5.0) + 32.0
}

fn pad_left(value: &str, width: usize) -> String {
    format!("{:>width$}", value, width = width)
}

fn visual_width(value: &str) -> usize {
    let bytes = value.as_bytes();
    let mut i = 0;
    let mut width = 0;
    while i < bytes.len() {
        if bytes[i] == 0x1b && i + 1 < bytes.len() && bytes[i + 1] == b'[' {
            i += 2;
            while i < bytes.len() {
                let b = bytes[i];
                i += 1;
                if (0x40..=0x7e).contains(&b) {
                    break;
                }
            }
            continue;
        }
        let ch = value[i..].chars().next().unwrap_or('\0');
        let ch_len = ch.len_utf8();
        width += UnicodeWidthChar::width(ch).unwrap_or(0);
        i += ch_len;
    }
    width
}

fn trim_to_visual_width(value: &str, max_width: usize) -> String {
    if max_width == 0 {
        return String::new();
    }
    let bytes = value.as_bytes();
    let mut i = 0;
    let mut width = 0;
    let mut result = String::new();
    while i < bytes.len() {
        if bytes[i] == 0x1b && i + 1 < bytes.len() && bytes[i + 1] == b'[' {
            let start = i;
            i += 2;
            while i < bytes.len() {
                let b = bytes[i];
                i += 1;
                if (0x40..=0x7e).contains(&b) {
                    break;
                }
            }
            if let Ok(seq) = std::str::from_utf8(&bytes[start..i]) {
                result.push_str(seq);
            }
            continue;
        }
        let ch = value[i..].chars().next().unwrap_or('\0');
        let ch_len = ch.len_utf8();
        let ch_width = UnicodeWidthChar::width(ch).unwrap_or(0);
        if width + ch_width > max_width {
            break;
        }
        result.push(ch);
        width += ch_width;
        i += ch_len;
    }
    result
}

fn pad_right_visual(value: &str, width: usize) -> String {
    let trimmed = trim_to_visual_width(value, width);
    let pad = width.saturating_sub(visual_width(&trimmed));
    format!("{}{}", trimmed, " ".repeat(pad))
}

fn pad_center_visual(value: &str, width: usize) -> String {
    let trimmed = trim_to_visual_width(value, width);
    let content_width = visual_width(&trimmed);
    let pad_total = width.saturating_sub(content_width);
    let left_pad = pad_total / 2;
    let right_pad = pad_total.saturating_sub(left_pad);
    format!("{}{}{}", " ".repeat(left_pad), trimmed, " ".repeat(right_pad))
}


fn pad_cell_right(value: &str, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    let inner_width = width.saturating_sub(1);
    format!("{} ", pad_left(value, inner_width))
}

fn render_current_cell(
    bar: &str,
    value: Option<&str>,
    width: usize,
    bar_width: usize,
) -> String {
    let mut cell = String::new();
    if width == 0 {
        return cell;
    }
    let bar_chars: String = bar.chars().take(bar_width).collect();
    let bar_len = bar_chars.chars().count();
    let bar_part = if bar_len >= bar_width {
        bar_chars
    } else {
        format!("{}{}", bar_chars, " ".repeat(bar_width - bar_len))
    };
    cell.push_str(&bar_part);
    if let Some(val) = value {
        let max_value_width = width.saturating_sub(bar_width + 2);
        let value_trimmed: String = val.chars().take(max_value_width).collect();
        let value_len = value_trimmed.chars().count();
        let left_pad = max_value_width.saturating_sub(value_len);
        cell.push(' ');
        cell.push_str(&" ".repeat(left_pad));
        cell.push_str(&value_trimmed);
        cell.push(' ');
    }
    let cell_len = cell.chars().count();
    if cell_len < width {
        cell.push_str(&" ".repeat(width - cell_len));
    } else if cell_len > width {
        return cell.chars().take(width).collect();
    }
    cell
}

struct SensorData {
    temp_in: f64,
    temp_out: f64,
    temp_ts1: f64,
    temp_ts2: f64,
    temp_unit: String,
    pins: Vec<PinData>,
    total_power: f64,
    total_current: f64,
    total_voltage: f64,
}

#[derive(Debug, Deserialize)]
struct SnapshotTemperature {
    #[serde(rename = "in")]
    temp_in: f64,
    #[serde(rename = "out")]
    temp_out: f64,
    ts1: f64,
    ts2: f64,
    unit: String,
}

#[derive(Debug, Deserialize)]
struct SnapshotPin {
    pin: usize,
    voltage: f64,
    current: f64,
    power: f64,
}

#[derive(Debug, Deserialize)]
struct SnapshotTotal {
    voltage: f64,
    current: f64,
    power: f64,
}

#[derive(Debug, Deserialize)]
struct Snapshot {
    timestamp: u64,
    timestamp_ms: u64,
    temperature: SnapshotTemperature,
    pins: Vec<SnapshotPin>,
    total: SnapshotTotal,
}

#[derive(Debug, Serialize, Deserialize)]
struct ControlMessage {
    action: String,
    payload: Option<DaemonSettings>,
}

#[derive(Debug, Deserialize)]
struct ControlResponse {
    ok: bool,
    message: String,
}

#[derive(Debug, Deserialize)]
struct DaemonStatusConfig {
    update_interval_s: f64,
    temperature_unit: String,
    decimal_places: u8,
    runtime_dir: String,
    device: String,
    log_level: String,
}

#[derive(Debug, Deserialize)]
struct DaemonStatus {
    version: String,
    start_timestamp: u64,
    start_time_local: String,
    uptime_seconds: u64,
    uptime_human: String,
    #[serde(default)]
    energy_wh: f64,
    config: DaemonStatusConfig,
}

struct PinData {
    current: f64,
    voltage: f64,
    power: f64,
}

fn read_sensor_data(runtime_dir: &str) -> Option<SensorData> {
    if !Path::new(runtime_dir).exists() {
        return None;
    }

    let snapshot_path = format!("{}/snapshot.json", runtime_dir);
    if !Path::new(&snapshot_path).exists() {
        return None;
    }

    let snapshot_contents = fs::read_to_string(&snapshot_path).ok()?;
    let snapshot: Snapshot = serde_json::from_str(&snapshot_contents).ok()?;
    let _ = snapshot.timestamp;
    let _ = snapshot.timestamp_ms;

    let mut pins_sorted = snapshot.pins;
    if pins_sorted.len() != 6 {
        return None;
    }
    pins_sorted.sort_by_key(|pin| pin.pin);
    if pins_sorted.iter().enumerate().any(|(i, pin)| pin.pin != i + 1) {
        return None;
    }

    let pins: Vec<PinData> = pins_sorted
        .into_iter()
        .map(|pin| PinData {
            current: pin.current,
            voltage: pin.voltage,
            power: pin.power,
        })
        .collect();

    let temp_unit = if snapshot.temperature.unit.to_uppercase() == "F" {
        "°F".to_string()
    } else {
        "°C".to_string()
    };

    Some(SensorData {
        temp_in: snapshot.temperature.temp_in,
        temp_out: snapshot.temperature.temp_out,
        temp_ts1: snapshot.temperature.ts1,
        temp_ts2: snapshot.temperature.ts2,
        temp_unit,
        pins,
        total_power: snapshot.total.power,
        total_current: snapshot.total.current,
        total_voltage: snapshot.total.voltage,
    })
}

// ============================================================================
// Terminal input and UI helpers
// ============================================================================

#[derive(Debug, Copy, Clone)]
enum Key {
    Char(char),
    Up,
    Down,
    Left,
    Right,
    Enter,
    Tab,
    Escape,
    Backspace,
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum SettingField {
    CliRefreshInterval,
    CliPerPinCurrentMax,
    CliAlarmPower,
    CliAlarmCurrentDiff,
    CliAlarmTemperature,
    CliAlarmBeepInterval,
    DaemonUpdateInterval,
    DaemonTemperatureUnit,
    DaemonDecimalPlaces,
    DaemonDevice,
    DaemonLogLevel,
}

fn read_key_event(timeout: Duration) -> io::Result<Option<Key>> {
    if !event::poll(timeout)? {
        return Ok(None);
    }
    if let Event::Key(key) = event::read()? {
        if key.kind != KeyEventKind::Press {
            return Ok(None);
        }
        let mapped = match key.code {
            KeyCode::Char(c) => Some(Key::Char(c)),
            KeyCode::Enter => Some(Key::Enter),
            KeyCode::Esc => Some(Key::Escape),
            KeyCode::Tab => Some(Key::Tab),
            KeyCode::Up => Some(Key::Up),
            KeyCode::Down => Some(Key::Down),
            KeyCode::Left => Some(Key::Left),
            KeyCode::Right => Some(Key::Right),
            KeyCode::Backspace => Some(Key::Backspace),
            _ => None,
        };
        return Ok(mapped);
    }
    Ok(None)
}

#[derive(Clone, Copy)]
enum View {
    Live,
    Settings,
    Help,
    ConfirmExit,
    ConfirmChanges,
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum ConfirmChoice {
    Yes,
    No,
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum ChangesChoice {
    Apply,
    Discard,
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum SettingsTab {
    Cli,
    Daemon,
}

struct UiState {
    view: View,
    previous_view: View,
    exit_return_view: View,
    active_tab: SettingsTab,
    cli_settings: CliConfig,
    cli_settings_applied: CliConfig,
    daemon_settings: DaemonSettings,
    daemon_settings_applied: DaemonSettings,
    selected_index: usize,
    confirm_choice: ConfirmChoice,
    confirm_changes_choice: ChangesChoice,
    status_message: Option<String>,
    status_since: Option<Instant>,
    sudo_prompt: Option<SudoPrompt>,
}

impl UiState {
    fn new(settings: DaemonSettings) -> Self {
        UiState {
            view: View::Live,
            previous_view: View::Live,
            exit_return_view: View::Live,
            active_tab: SettingsTab::Cli,
            cli_settings: CliConfig::load(),
            cli_settings_applied: CliConfig::load(),
            daemon_settings: settings.clone(),
            daemon_settings_applied: settings,
            selected_index: 0,
            confirm_choice: ConfirmChoice::No,
            confirm_changes_choice: ChangesChoice::Discard,
            status_message: None,
            status_since: None,
            sudo_prompt: None,
        }
    }

    fn set_status(&mut self, message: String) {
        self.status_message = Some(message);
        self.status_since = Some(Instant::now());
    }

    fn status_text(&self) -> Option<String> {
        if let (Some(msg), Some(since)) = (&self.status_message, &self.status_since) {
            if since.elapsed().as_secs() < 4 {
                return Some(msg.clone());
            }
        }
        None
    }
}

fn settings_item_count(tab: SettingsTab) -> usize {
    match tab {
        SettingsTab::Cli => 6,
        SettingsTab::Daemon => 5,
    }
}

fn settings_item_label_value(ui: &UiState, tab: SettingsTab, index: usize) -> (String, String) {
    match tab {
        SettingsTab::Cli => match index {
            0 => ("Refresh interval".to_string(), format!("{:.3}s", ui.cli_settings.interval)),
            1 => ("Per-pin current max (A)".to_string(), format!("{:.0}A", ui.cli_settings.per_pin_current_max)),
            2 => ("Alarm power (W)".to_string(), format!("{:.0}W", ui.cli_settings.alarm_power)),
            3 => ("Alarm current diff (A)".to_string(), format!("{:.1}A", ui.cli_settings.alarm_current_diff)),
            4 => ("Alarm temperature".to_string(), format!("{:.0}", ui.cli_settings.alarm_temperature)),
            5 => ("Alarm beep interval".to_string(), format!("{:.3}s", ui.cli_settings.alarm_beep_interval)),
            _ => (String::new(), String::new()),
        },
        SettingsTab::Daemon => match index {
            0 => ("Update interval".to_string(), format!("{:.3}s", ui.daemon_settings.update_interval)),
            1 => ("Temperature unit".to_string(), ui.daemon_settings.temperature_unit.clone()),
            2 => ("Decimal places".to_string(), ui.daemon_settings.decimal_places.to_string()),
            3 => ("Device".to_string(), ui.daemon_settings.device.clone()),
            4 => ("Log level".to_string(), ui.daemon_settings.log_level.clone()),
            _ => (String::new(), String::new()),
        },
    }
}

fn active_setting_field(tab: SettingsTab, index: usize) -> Option<SettingField> {
    match tab {
        SettingsTab::Cli => match index {
            0 => Some(SettingField::CliRefreshInterval),
            1 => Some(SettingField::CliPerPinCurrentMax),
            2 => Some(SettingField::CliAlarmPower),
            3 => Some(SettingField::CliAlarmCurrentDiff),
            4 => Some(SettingField::CliAlarmTemperature),
            5 => Some(SettingField::CliAlarmBeepInterval),
            _ => None,
        },
        SettingsTab::Daemon => match index {
            0 => Some(SettingField::DaemonUpdateInterval),
            1 => Some(SettingField::DaemonTemperatureUnit),
            2 => Some(SettingField::DaemonDecimalPlaces),
            3 => Some(SettingField::DaemonDevice),
            4 => Some(SettingField::DaemonLogLevel),
            _ => None,
        },
    }
}

fn clamp_f64(value: f64, min: f64, max: f64) -> f64 {
    if value < min {
        min
    } else if value > max {
        max
    } else {
        value
    }
}

fn round_to(value: f64, decimals: u32) -> f64 {
    let factor = 10f64.powi(decimals as i32);
    (value * factor).round() / factor
}

fn apply_setting_delta(ui: &mut UiState, field: SettingField, delta: i32) -> bool {
    match field {
        SettingField::CliRefreshInterval => {
            let step = 0.250;
            let mut value = ui.cli_settings.interval + (delta as f64) * step;
            value = clamp_f64(value, 0.250, 3.000);
            ui.cli_settings.interval = round_to(value, 3);
            true
        }
        SettingField::CliPerPinCurrentMax => {
            let step = 1.0;
            let mut value = ui.cli_settings.per_pin_current_max + (delta as f64) * step;
            value = clamp_f64(value, 2.0, 20.0);
            ui.cli_settings.per_pin_current_max = round_to(value, 0);
            true
        }
        SettingField::CliAlarmPower => {
            let step = 10.0;
            let mut value = ui.cli_settings.alarm_power + (delta as f64) * step;
            value = clamp_f64(value, 100.0, 1000.0);
            ui.cli_settings.alarm_power = round_to(value, 0);
            true
        }
        SettingField::CliAlarmCurrentDiff => {
            let step = 0.1;
            let mut value = ui.cli_settings.alarm_current_diff + (delta as f64) * step;
            value = clamp_f64(value, 0.1, 5.0);
            ui.cli_settings.alarm_current_diff = round_to(value, 1);
            true
        }
        SettingField::CliAlarmTemperature => {
            let step = 1.0;
            let mut value = ui.cli_settings.alarm_temperature + (delta as f64) * step;
            value = clamp_f64(value, 40.0, 100.0);
            ui.cli_settings.alarm_temperature = round_to(value, 0);
            true
        }
        SettingField::CliAlarmBeepInterval => {
            let step = 0.250;
            let mut value = ui.cli_settings.alarm_beep_interval + (delta as f64) * step;
            value = clamp_f64(value, 0.250, 5.000);
            ui.cli_settings.alarm_beep_interval = round_to(value, 3);
            true
        }
        SettingField::DaemonUpdateInterval => {
            let step = 0.250;
            let mut value = ui.daemon_settings.update_interval + (delta as f64) * step;
            value = clamp_f64(value, 0.250, 3.000);
            ui.daemon_settings.update_interval = round_to(value, 3);
            true
        }
        SettingField::DaemonTemperatureUnit => {
            ui.daemon_settings.temperature_unit = if ui.daemon_settings.temperature_unit.to_uppercase() == "C" {
                "F".to_string()
            } else {
                "C".to_string()
            };
            true
        }
        SettingField::DaemonDecimalPlaces => {
            let step = 1i32;
            let mut value = ui.daemon_settings.decimal_places as i32 + delta * step;
            if value < 0 {
                value = 0;
            }
            if value > 3 {
                value = 3;
            }
            ui.daemon_settings.decimal_places = value as u8;
            true
        }
        SettingField::DaemonDevice => false,
        SettingField::DaemonLogLevel => {
            let levels = ["error", "warn", "info", "debug", "trace"];
            let current = ui.daemon_settings.log_level.to_lowercase();
            let mut idx = levels.iter().position(|l| *l == current).unwrap_or(0) as i32;
            idx += delta;
            if idx < 0 {
                idx = 0;
            }
            if idx as usize >= levels.len() {
                idx = (levels.len() - 1) as i32;
            }
            ui.daemon_settings.log_level = levels[idx as usize].to_string();
            true
        }
    }
}

fn has_unsaved_changes(ui: &UiState) -> bool {
    !collect_unsaved_changes(ui).0.is_empty() || !collect_unsaved_changes(ui).1.is_empty()
}

fn collect_unsaved_changes(ui: &UiState) -> (Vec<String>, Vec<String>) {
    let mut cli = Vec::new();
    let mut daemon = Vec::new();

    let cli_fields = [
        (SettingField::CliRefreshInterval, "Refresh interval"),
        (SettingField::CliPerPinCurrentMax, "Per-pin current max (A)"),
        (SettingField::CliAlarmPower, "Alarm power (W)"),
        (SettingField::CliAlarmCurrentDiff, "Alarm current diff (A)"),
        (SettingField::CliAlarmTemperature, "Alarm temperature"),
        (SettingField::CliAlarmBeepInterval, "Alarm beep interval"),
    ];
    for (field, label) in cli_fields {
        if let Some((old, new)) = format_change(field, ui) {
            cli.push(format!("CLI: {}: {} -> {}", label, old, new));
        }
    }

    let daemon_fields = [
        (SettingField::DaemonUpdateInterval, "Update interval"),
        (SettingField::DaemonTemperatureUnit, "Temperature unit"),
        (SettingField::DaemonDecimalPlaces, "Decimal places"),
        (SettingField::DaemonDevice, "Device"),
        (SettingField::DaemonLogLevel, "Log level"),
    ];
    for (field, label) in daemon_fields {
        if let Some((old, new)) = format_change(field, ui) {
            daemon.push(format!("DAEMON: {}: {} -> {}", label, old, new));
        }
    }

    (cli, daemon)
}

fn format_change(field: SettingField, ui: &UiState) -> Option<(String, String)> {
    match field {
        SettingField::CliRefreshInterval => diff_fmt(ui.cli_settings_applied.interval, ui.cli_settings.interval, |v| format!("{:.3}s", v)),
        SettingField::CliPerPinCurrentMax => diff_fmt(ui.cli_settings_applied.per_pin_current_max, ui.cli_settings.per_pin_current_max, |v| format!("{:.0}A", v)),
        SettingField::CliAlarmPower => diff_fmt(ui.cli_settings_applied.alarm_power, ui.cli_settings.alarm_power, |v| format!("{:.0}W", v)),
        SettingField::CliAlarmCurrentDiff => diff_fmt(ui.cli_settings_applied.alarm_current_diff, ui.cli_settings.alarm_current_diff, |v| format!("{:.1}A", v)),
        SettingField::CliAlarmTemperature => diff_fmt(ui.cli_settings_applied.alarm_temperature, ui.cli_settings.alarm_temperature, |v| format!("{:.0}", v)),
        SettingField::CliAlarmBeepInterval => diff_fmt(ui.cli_settings_applied.alarm_beep_interval, ui.cli_settings.alarm_beep_interval, |v| format!("{:.0}s", v)),
        SettingField::DaemonUpdateInterval => diff_fmt(ui.daemon_settings_applied.update_interval, ui.daemon_settings.update_interval, |v| format!("{:.3}s", v)),
        SettingField::DaemonTemperatureUnit => diff_str(&ui.daemon_settings_applied.temperature_unit, &ui.daemon_settings.temperature_unit),
        SettingField::DaemonDecimalPlaces => diff_int(ui.daemon_settings_applied.decimal_places, ui.daemon_settings.decimal_places),
        SettingField::DaemonDevice => diff_str(&ui.daemon_settings_applied.device, &ui.daemon_settings.device),
        SettingField::DaemonLogLevel => diff_str(&ui.daemon_settings_applied.log_level, &ui.daemon_settings.log_level),
    }
}

fn diff_fmt<F: Fn(f64) -> String>(old: f64, new: f64, fmt: F) -> Option<(String, String)> {
    if (old - new).abs() > 1e-9 {
        Some((fmt(old), fmt(new)))
    } else {
        None
    }
}

fn diff_str(old: &str, new: &str) -> Option<(String, String)> {
    if old != new {
        Some((old.to_string(), new.to_string()))
    } else {
        None
    }
}

fn diff_int(old: u8, new: u8) -> Option<(String, String)> {
    if old != new {
        Some((old.to_string(), new.to_string()))
    } else {
        None
    }
}

fn discard_changes(ui: &mut UiState) {
    ui.cli_settings = ui.cli_settings_applied.clone();
    ui.daemon_settings = ui.daemon_settings_applied.clone();
}

fn apply_all_changes(
    ui: &mut UiState,
    config: &mut CliConfig,
    runtime_dir: &str,
    daemon_update_interval: &mut f64,
) -> Result<ApplyOutcome, String> {
    let (cli_changes, daemon_changes) = collect_unsaved_changes(ui);
    if cli_changes.is_empty() && daemon_changes.is_empty() {
        return Ok(ApplyOutcome::Applied(ApplyReport { applied: false, daemon_restarted: false }));
    }

    if !cli_changes.is_empty() {
        *config = ui.cli_settings.clone();
        config.save();
        ui.cli_settings_applied = ui.cli_settings.clone();
    }

    let mut daemon_restarted = false;
    if !daemon_changes.is_empty() {
        let message = ControlMessage {
            action: "apply_config".to_string(),
            payload: Some(ui.daemon_settings.clone()),
        };
        match send_control_message(runtime_dir, &message) {
            Ok(response) => {
                if !response.ok {
                    return Err(response.message);
                }
                ui.daemon_settings_applied = ui.daemon_settings.clone();
                *daemon_update_interval = ui.daemon_settings.update_interval;
                daemon_restarted = true;
            }
            Err(err) => {
                if is_permission_denied(&err) {
                    let control_path = write_control_temp(&message)?;
                    let username = std::env::var("USER").unwrap_or_else(|_| "user".to_string());
                    ui.sudo_prompt = Some(SudoPrompt {
                        username,
                        input: String::new(),
                        error: None,
                        control_path,
                    });
                    return Ok(ApplyOutcome::NeedsSudo);
                } else {
                    return Err(err);
                }
            }
        }
    }

    Ok(ApplyOutcome::Applied(ApplyReport { applied: true, daemon_restarted }))
}

struct ApplyReport {
    applied: bool,
    daemon_restarted: bool,
}

struct SudoPrompt {
    username: String,
    input: String,
    error: Option<String>,
    control_path: PathBuf,
}

enum ApplyOutcome {
    Applied(ApplyReport),
    NeedsSudo,
}

fn read_daemon_status(runtime_dir: &str) -> Option<DaemonStatus> {
    let path = format!("{}/daemon.json", runtime_dir);
    let contents = fs::read_to_string(path).ok()?;
    serde_json::from_str(&contents).ok()
}

fn daemon_settings_from_status(status: &DaemonStatus) -> DaemonSettings {
    DaemonSettings {
        update_interval: status.config.update_interval_s,
        temperature_unit: status.config.temperature_unit.clone(),
        decimal_places: status.config.decimal_places,
        runtime_dir: status.config.runtime_dir.clone(),
        device: status.config.device.clone(),
        log_level: status.config.log_level.clone(),
    }
}

fn load_settings_for_ui(runtime_dir: &str) -> (CliConfig, DaemonSettings) {
    let cli_settings = CliConfig::load();
    let daemon_settings = if let Some(status) = read_daemon_status(runtime_dir) {
        daemon_settings_from_status(&status)
    } else {
        DaemonSettings::load()
    };
    (cli_settings, daemon_settings)
}

fn send_control_message(runtime_dir: &str, message: &ControlMessage) -> Result<ControlResponse, String> {
    let socket_path = format!("{}/control.sock", runtime_dir);
    let mut stream = UnixStream::connect(&socket_path)
        .map_err(|e| format!("Failed to connect control socket: {}", e))?;
    let payload = serde_json::to_string(message)
        .map_err(|e| format!("Failed to serialize control message: {}", e))?;
    stream.write_all(payload.as_bytes())
        .map_err(|e| format!("Failed to write control message: {}", e))?;
    let _ = stream.shutdown(std::net::Shutdown::Write);

    let mut response_buf = String::new();
    stream.read_to_string(&mut response_buf)
        .map_err(|e| format!("Failed to read control response: {}", e))?;
    let response: ControlResponse = serde_json::from_str(&response_buf)
        .map_err(|e| format!("Invalid control response: {}", e))?;
    Ok(response)
}

fn write_control_temp(message: &ControlMessage) -> Result<PathBuf, String> {
    let payload = serde_json::to_string(message)
        .map_err(|e| format!("Failed to serialize control message: {}", e))?;
    let mut path = std::env::temp_dir();
    path.push(format!("wireview-control-{}.json", std::process::id()));
    fs::write(&path, payload)
        .map_err(|e| format!("Failed to write temp file: {}", e))?;
    let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    Ok(path)
}

fn run_sudo_control_with_password(control_path: &Path, password: &str) -> Result<(), String> {
    let exe = std::env::current_exe()
        .map_err(|e| format!("Failed to locate executable: {}", e))?;
    let mut child = Command::new("sudo")
        .arg("-S")
        .arg("-p")
        .arg("")
        .env("SUDO_PROMPT", "")
        .arg(exe)
        .arg("--control")
        .arg(control_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Failed to run sudo: {}", e))?;
    if let Some(mut stdin) = child.stdin.take() {
        let payload = format!("{}\n", password);
        stdin.write_all(payload.as_bytes())
            .map_err(|e| format!("Failed to write sudo password: {}", e))?;
    }
    let status = child.wait()
        .map_err(|e| format!("Failed to wait for sudo: {}", e))?;
    if status.success() {
        Ok(())
    } else {
        Err("sudo command failed".to_string())
    }
}

fn is_permission_denied(err: &str) -> bool {
    err.contains("Permission denied") || err.contains("os error 13")
}

fn run_control_mode(control_path: &str) -> Result<(), String> {
    let contents = fs::read_to_string(control_path)
        .map_err(|e| format!("Failed to read control file: {}", e))?;
    let message: ControlMessage = serde_json::from_str(&contents)
        .map_err(|e| format!("Invalid control file: {}", e))?;
    let runtime_dir = DaemonSettings::load().runtime_dir;
    let response = send_control_message(&runtime_dir, &message)?;
    if response.ok {
        println!("{}", response.message);
        Ok(())
    } else {
        Err(response.message)
    }
}


fn render_settings_view_string(ui: &UiState, term_width: usize) -> String {
    let left_width = 80usize;
    let right_width = 50usize;
    let gap = 2usize;
    let total_width = left_width + gap + right_width;
    if term_width < left_width {
        return String::new();
    }
    let show_right = term_width >= total_width;
    let total = if show_right { total_width } else { left_width };
    let left_pad = term_width.saturating_sub(total) / 2;
    let pad = " ".repeat(left_pad);

    let build_tab_col = |text: &str, active: bool, col_width: usize| -> String {
        let mut base = pad_center_visual(text, col_width);
        if let Some(pos) = base.find(text) {
            if active {
                let len = text.len();
                let mut chars: Vec<char> = base.chars().collect();
                if pos >= 2 && pos + len + 1 < col_width {
                    chars[pos - 2] = '[';
                    chars[pos - 1] = ' ';
                    chars[pos + len] = ' ';
                    chars[pos + len + 1] = ']';
                } else if pos >= 1 && pos + len < col_width {
                    chars[pos - 1] = '[';
                    chars[pos + len] = ']';
                }
                base = chars.into_iter().collect();
            }
            if active {
                return invert_action_word(&base, text);
            }
        }
        base
    };

    let build_box_lines = |width: usize, content_lines: Vec<String>, center: bool| -> Vec<String> {
        let inner = width.saturating_sub(2);
        let mut lines = Vec::new();
        lines.push(format!("┌{}┐", "─".repeat(inner)));
        for line in content_lines {
            let trimmed = trim_to_visual_width(&line, inner);
            let padded = if center {
                pad_center_visual(&trimmed, inner)
            } else {
                pad_right_visual(&trimmed, inner)
            };
            lines.push(format!("│{}│", padded));
        }
        lines.push(format!("└{}┘", "─".repeat(inner)));
        lines
    };

    let build_orange_box_lines = |width: usize, content_lines: Vec<String>, center: bool| -> Vec<String> {
        let inner = width.saturating_sub(2);
        let mut lines = Vec::new();
        let orange = "\x1b[38;5;208m";
        let reset = "\x1b[0m";
        lines.push(format!("{}╔{}╗{}", orange, "═".repeat(inner), reset));
        for line in content_lines {
            let trimmed = trim_to_visual_width(&line, inner);
            let padded = if center {
                pad_center_visual(&trimmed, inner)
            } else {
                pad_right_visual(&trimmed, inner)
            };
            lines.push(format!("{}║{}{}{}║{}", orange, reset, padded, orange, reset));
        }
        lines.push(format!("{}╚{}╝{}", orange, "═".repeat(inner), reset));
        lines
    };

    let mut output = Vec::new();
    let render_side_by_side = |left_lines: Vec<String>, right_lines: Vec<String>, output: &mut Vec<String>| {
        let max_len = left_lines.len().max(right_lines.len());
        let left_blank = " ".repeat(left_width);
        let right_blank = " ".repeat(right_width);
        for i in 0..max_len {
            let left_line = left_lines.get(i).cloned().unwrap_or_else(|| left_blank.clone());
            if !show_right || right_lines.is_empty() {
                output.push(format!("{}{}", pad, left_line));
            } else {
                let right_line = right_lines.get(i).cloned().unwrap_or_else(|| right_blank.clone());
                output.push(format!("{}{}{}{}", pad, left_line, " ".repeat(gap), right_line));
            }
        }
    };

    let title_lines = build_box_lines(
        total,
        vec!["".to_string(), "SETTINGS".to_string(), "".to_string()],
        true,
    );
    for line in title_lines {
        output.push(format!("{}{}", pad, line));
    }
    output.push(String::new());

    let left_inner = left_width.saturating_sub(2);
    let decorate_line = |line: &str, selected: bool| -> String {
        if selected {
            let trimmed = trim_to_visual_width(line, left_inner.saturating_sub(6));
            let decorated = format!("<  {}  >", trimmed);
            let centered = pad_center_visual(&decorated, left_inner);
            invert_action_word(&centered, &trimmed)
        } else {
            pad_center_visual(&trim_to_visual_width(line, left_inner), left_inner)
        }
    };

    let col_width = left_inner / 2;
    let col_widths = [col_width + (left_inner % 2), col_width];
    let cli_text = "WIREVIEW CLI";
    let daemon_text = "WIREVIEW DAEMON";
    let tab_line = format!(
        "{}{}",
        build_tab_col(cli_text, ui.active_tab == SettingsTab::Cli, col_widths[0]),
        build_tab_col(daemon_text, ui.active_tab == SettingsTab::Daemon, col_widths[1])
    );

    let mut left_content = Vec::new();
    left_content.push("".to_string());
    left_content.push(tab_line);
    left_content.push("".to_string());
    let items_count = settings_item_count(ui.active_tab);
    for index in 0..items_count {
        let (label, value) = settings_item_label_value(ui, ui.active_tab, index);
        let line = format!("{}: {}", label, value);
        let row = decorate_line(&line, ui.selected_index == index + 1);
        left_content.push(row);
        left_content.push("".to_string());
    }
    let left_lines = build_box_lines(left_width, left_content, false);

    let mut right_lines = Vec::new();
    if show_right {
        if let Some(hint_lines) = settings_hint_lines(ui) {
            let mut hint_content = Vec::new();
            hint_content.push("".to_string());
            let mut first = true;
            for hint in hint_lines {
                let wrapped = wrap_hint_lines(&hint, right_width.saturating_sub(2));
                if !first {
                    hint_content.push("".to_string());
                }
                first = false;
                for line in wrapped {
                    let centered = pad_center_visual(&line, right_width.saturating_sub(6));
                    hint_content.push(format!("  {}  ", centered));
                }
            }
            hint_content.push("".to_string());
            right_lines = build_box_lines(right_width, hint_content, false);
        }

        let (cli_changes, daemon_changes) = collect_unsaved_changes(ui);
        if !cli_changes.is_empty() || !daemon_changes.is_empty() {
            let mut changes_content = Vec::new();
            changes_content.push("".to_string());
            if !cli_changes.is_empty() {
                changes_content.push("  UNSAVED CHANGES (CLI)".to_string());
                for change in cli_changes {
                    for line in wrap_change_lines(&change, right_width.saturating_sub(2)) {
                        changes_content.push(format!("  {}", line));
                    }
                }
                if !daemon_changes.is_empty() {
                    changes_content.push("".to_string());
                }
            }
            if !daemon_changes.is_empty() {
                changes_content.push("  UNSAVED CHANGES (DAEMON)".to_string());
                for change in daemon_changes {
                    for line in wrap_change_lines(&change, right_width.saturating_sub(2)) {
                        changes_content.push(format!("  {}", line));
                    }
                }
            }
            changes_content.push("".to_string());
            let changes_lines = build_box_lines(right_width, changes_content, false);
            if right_lines.is_empty() {
                right_lines = changes_lines;
            } else {
                right_lines.push(" ".repeat(right_width));
                right_lines.extend(changes_lines);
            }
        }
    }

    render_side_by_side(left_lines, right_lines, &mut output);
    output.push(String::new());

    let actions = "ENTER/A Apply & Restart   ESC/B Back   H Help   Q Quit";
    let actions_inner = left_width.saturating_sub(2);
    let actions_centered = pad_center_visual(&trim_to_visual_width(actions, actions_inner), actions_inner);
    let actions_centered = invert_action_word(&actions_centered, "ENTER");
    let actions_centered = invert_action_word(&actions_centered, "ESC");
    let actions_centered = invert_action_letters(&actions_centered, &['A', 'B', 'H', 'Q']);
    let action_lines = build_box_lines(left_width, vec!["".to_string(), actions_centered, "".to_string()], false);

    let status_lines = if show_right {
        if let Some(status) = ui.status_text() {
            let status_text = format!("  STATUS: {}  ", status);
            build_box_lines(right_width, vec!["".to_string(), status_text, "".to_string()], false)
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };

    render_side_by_side(action_lines, status_lines, &mut output);

    if let Some(prompt) = &ui.sudo_prompt {
        output.push(String::new());
        let mut prompt_content = Vec::new();
        let orange = "\x1b[38;5;208m";
        let reset = "\x1b[0m";
        let heading = format!("{}SUDO PASSWORD REQUIRED{}", orange, reset);
        prompt_content.push("".to_string());
        prompt_content.push(heading);
        prompt_content.push(format!("User: {}", prompt.username));
        prompt_content.push("".to_string());
        let mask = "*".repeat(prompt.input.len());
        let password_line = format!("Password: {}", mask);
        prompt_content.push(password_line);
        if let Some(error) = &prompt.error {
            prompt_content.push(format!("\x1b[31m{}\x1b[0m", error));
        }
        prompt_content.push("".to_string());
        prompt_content.push("ENTER Apply   ESC Cancel".to_string());
        prompt_content.push("".to_string());
        let prompt_lines = build_orange_box_lines(total, prompt_content, true);
        for line in prompt_lines {
            output.push(format!("{}{}", pad, line));
        }
    }

    output.join("\n")
}

fn render_help_view_string(runtime_dir: &str, term_width: usize) -> String {
    let target_width = 80usize;
    let box_width = if term_width >= target_width { target_width } else { term_width };
    if box_width < 4 {
        return "HELP".to_string();
    }
    let inner_width = box_width - 2;
    let left_pad = term_width.saturating_sub(box_width) / 2;
    let pad = " ".repeat(left_pad);
    let border_top = format!("{}┌{}┐", pad, "─".repeat(inner_width));
    let border_bottom = format!("{}└{}┘", pad, "─".repeat(inner_width));
    let boxed_line = |content: &str| -> String {
        let trimmed = trim_to_visual_width(content, inner_width);
        let padded = pad_right_visual(&trimmed, inner_width);
        format!("{}│{}│", pad, padded)
    };
    let boxed_center_line = |content: &str| -> String {
        let trimmed = trim_to_visual_width(content, inner_width);
        let padded = pad_center_visual(&trimmed, inner_width);
        format!("{}│{}│", pad, padded)
    };

    let mut output = Vec::new();
    output.push(border_top.clone());
    output.push(boxed_line(""));
    output.push(boxed_center_line("HELP"));
    output.push(boxed_line(""));
    output.push(border_bottom.clone());
    output.push(String::new());

    let (daemon_version, daemon_start, daemon_start_ts, daemon_uptime, daemon_interval, daemon_energy) = if let Some(status) = read_daemon_status(runtime_dir) {
        (
            status.version,
            status.start_time_local,
            status.start_timestamp.to_string(),
            format!("{} ({}s)", status.uptime_human, status.uptime_seconds),
            format!(
                "{}s",
                format_number(status.config.update_interval_s, status.config.decimal_places)
            ),
            format_energy(status.energy_wh, status.config.decimal_places),
        )
    } else {
        (
            "unknown".to_string(),
            "unknown".to_string(),
            "unknown".to_string(),
            "unknown".to_string(),
            "unknown".to_string(),
            "unknown".to_string(),
        )
    };

    let info_lines = [
        format!("CLI Version: {}", VERSION),
        format!("Daemon Version: {}", daemon_version),
        format!("Daemon Start: {}", daemon_start),
        format!("Daemon Start TS: {}", daemon_start_ts),
        format!("Daemon Uptime: {}", daemon_uptime),
        format!("Daemon Power Used: {}", daemon_energy),
        format!("Daemon Data Interval: {}", daemon_interval),
    ];
    let info_pad = "     ";

    output.push(border_top.clone());
    output.push(boxed_line(""));
    for line in info_lines {
        let padded_line = format!("{}{}", info_pad, line);
        output.push(boxed_line(&padded_line));
        output.push(boxed_line(""));
    }
    output.push(border_bottom.clone());
    output.push(String::new());

    let actions = "ESC/B Back   S Settings   Q Quit";
    let actions_centered = pad_center_visual(&trim_to_visual_width(actions, inner_width), inner_width);
    let actions_centered = invert_action_word(&actions_centered, "ESC");
    let actions_centered = invert_action_letters(&actions_centered, &['B', 'S', 'Q']);
    output.push(border_top);
    output.push(boxed_line(""));
    output.push(format!("{}│{}│", pad, actions_centered));
    output.push(boxed_line(""));
    output.push(border_bottom);

    output.join("\n")
}

fn render_confirm_exit_string(ui: &UiState, term_width: usize) -> String {
    let target_width = 80usize;
    let box_width = if term_width >= target_width { target_width } else { term_width };
    if box_width < 4 {
        return "EXIT WIREVIEW?  [Y] Yes  [N] No".to_string();
    }
    let inner_width = box_width - 2;
    let left_pad = term_width.saturating_sub(box_width) / 2;
    let pad = " ".repeat(left_pad);
    let border_top = format!("{}┌{}┐", pad, "─".repeat(inner_width));
    let border_bottom = format!("{}└{}┘", pad, "─".repeat(inner_width));
    let boxed_line = |content: &str| -> String {
        let trimmed = trim_to_visual_width(content, inner_width);
        let padded = pad_right_visual(&trimmed, inner_width);
        format!("{}│{}│", pad, padded)
    };
    let boxed_center_line = |content: &str| -> String {
        let trimmed = trim_to_visual_width(content, inner_width);
        let padded = pad_center_visual(&trimmed, inner_width);
        format!("{}│{}│", pad, padded)
    };
    let boxed_raw_line = |content: &str| -> String {
        format!("{}│{}│", pad, content)
    };

    let mut output = Vec::new();
    output.push(border_top.clone());
    output.push(boxed_line(""));
    output.push(boxed_center_line("EXIT WIREVIEW?"));
    output.push(boxed_line(""));
    output.push(border_bottom.clone());
    output.push(String::new());

    let yes_plain = "[Y] Yes";
    let no_plain = "[ESC/N] No";
    let choice_plain = format!("{}        {}", yes_plain, no_plain);
    let centered_plain = pad_center_visual(&choice_plain, inner_width);
    let mut choice_line = centered_plain;
    if ui.confirm_choice == ConfirmChoice::Yes {
        choice_line = invert_action_word(&choice_line, yes_plain);
    } else {
        choice_line = invert_action_word(&choice_line, no_plain);
    }

    output.push(border_top.clone());
    output.push(boxed_line(""));
    output.push(boxed_line(""));
    output.push(boxed_line(""));
    output.push(boxed_raw_line(&choice_line));
    output.push(boxed_line(""));
    output.push(boxed_line(""));
    output.push(border_bottom);

    output.join("\n")
}

fn render_confirm_changes_string(ui: &UiState, term_width: usize) -> String {
    let target_width = 80usize;
    let box_width = if term_width >= target_width { target_width } else { term_width };
    if box_width < 4 {
        return "UNSAVED CHANGES".to_string();
    }
    let inner_width = box_width - 2;
    let left_pad = term_width.saturating_sub(box_width) / 2;
    let pad = " ".repeat(left_pad);
    let border_top = format!("{}┌{}┐", pad, "─".repeat(inner_width));
    let border_bottom = format!("{}└{}┘", pad, "─".repeat(inner_width));
    let boxed_line = |content: &str| -> String {
        let trimmed = trim_to_visual_width(content, inner_width);
        let padded = pad_right_visual(&trimmed, inner_width);
        format!("{}│{}│", pad, padded)
    };
    let boxed_center_line = |content: &str| -> String {
        let trimmed = trim_to_visual_width(content, inner_width);
        let padded = pad_center_visual(&trimmed, inner_width);
        format!("{}│{}│", pad, padded)
    };

    let mut output = Vec::new();
    output.push(border_top.clone());
    output.push(boxed_line(""));
    output.push(boxed_center_line("UNSAVED CHANGES"));
    output.push(boxed_line(""));
    output.push(border_bottom.clone());
    output.push(String::new());

    let (cli_changes, daemon_changes) = collect_unsaved_changes(ui);
    output.push(border_top.clone());
    output.push(boxed_line(""));
    if !cli_changes.is_empty() {
        output.push(boxed_line("  CLI"));
        for change in cli_changes {
            for line in wrap_change_lines(&change, inner_width) {
                let padded = format!("  {}", line);
                output.push(boxed_line(&padded));
            }
        }
        if !daemon_changes.is_empty() {
            output.push(boxed_line(""));
        }
    }
    if !daemon_changes.is_empty() {
        output.push(boxed_line("  DAEMON"));
        for change in daemon_changes {
            for line in wrap_change_lines(&change, inner_width) {
                let padded = format!("  {}", line);
                output.push(boxed_line(&padded));
            }
        }
    }
    output.push(boxed_line(""));
    output.push(border_bottom.clone());
    output.push(String::new());

    let apply = "Apply";
    let discard = "Discard";
    let choice_plain = format!("{}     {}", apply, discard);
    let centered_plain = pad_center_visual(&choice_plain, inner_width);
    let choice_line = match ui.confirm_changes_choice {
        ChangesChoice::Apply => invert_action_word(&centered_plain, apply),
        ChangesChoice::Discard => invert_action_word(&centered_plain, discard),
    };

    output.push(border_top);
    output.push(boxed_line(""));
    output.push(format!("{}│{}│", pad, choice_line));
    output.push(boxed_line(""));
    output.push(border_bottom);

    output.join("\n")
}

fn invert_action_letter(text: &str, letter: char) -> String {
    if let Some(pos) = text.find(letter) {
        let mut result = String::new();
        result.push_str(&text[..pos]);
        result.push_str("\x1b[7m");
        result.push(letter);
        result.push_str("\x1b[0m");
        result.push_str(&text[pos + letter.len_utf8()..]);
        result
    } else {
        text.to_string()
    }
}

fn invert_action_letters(text: &str, letters: &[char]) -> String {
    let mut result = text.to_string();
    for &letter in letters {
        result = invert_action_letter(&result, letter);
    }
    result
}

fn invert_action_word(text: &str, word: &str) -> String {
    if let Some(pos) = text.find(word) {
        let mut result = String::new();
        result.push_str(&text[..pos]);
        result.push_str("\x1b[7m");
        result.push_str(word);
        result.push_str("\x1b[0m");
        result.push_str(&text[pos + word.len()..]);
        result
    } else {
        text.to_string()
    }
}

fn settings_hint_lines(ui: &UiState) -> Option<Vec<String>> {
    let on_tab_row = ui.selected_index == 0;
    if on_tab_row {
        return match ui.active_tab {
            SettingsTab::Cli => Some(vec!["CLI settings control refresh and alarm thresholds.".to_string()]),
            SettingsTab::Daemon => Some(vec!["Daemon settings control sampling and output format.".to_string()]),
        };
    }

    let item_index = ui.selected_index.saturating_sub(1);
    let base_hint = match ui.active_tab {
        SettingsTab::Cli => match item_index {
            0 => Some("Live UI refresh interval (seconds).".to_string()),
            1 => Some("Max current scale for bars/history.".to_string()),
            2 => Some("Power threshold for alarms (W).".to_string()),
            3 => Some("Threshold for max-min current delta.".to_string()),
            4 => Some("Temperature threshold for alarms.".to_string()),
            5 => Some("Bell interval while any alarm is active.".to_string()),
            _ => None,
        },
        SettingsTab::Daemon => match item_index {
            0 => Some("Daemon sampling interval (seconds).".to_string()),
            1 => Some("Output temperature unit (C/F).".to_string()),
            2 => Some("Precision for formatted values.".to_string()),
            3 => Some("Device path or auto-detect.".to_string()),
            4 => Some("Journal log verbosity.".to_string()),
            _ => None,
        },
    };

    let field = active_setting_field(ui.active_tab, item_index)?;
    let mut lines = Vec::new();
    let base_text = base_hint.unwrap_or_default();

    match field {
        SettingField::CliRefreshInterval => {
            lines.push("Use Left/Right to change value.".to_string());
            lines.push(base_text);
            lines.push("Range: 0.250-3.000s".to_string());
            lines.push("Step: 0.250s".to_string());
        }
        SettingField::CliPerPinCurrentMax => {
            lines.push("Use Left/Right to change value.".to_string());
            lines.push(base_text);
            lines.push("Range: 2-20A".to_string());
            lines.push("Step: 1A".to_string());
        }
        SettingField::CliAlarmPower => {
            lines.push("Use Left/Right to change value.".to_string());
            lines.push(base_text);
            lines.push("Range: 100-1000W".to_string());
            lines.push("Step: 10W".to_string());
        }
        SettingField::CliAlarmCurrentDiff => {
            lines.push("Use Left/Right to change value.".to_string());
            lines.push(base_text);
            lines.push("Range: 0.1-5.0A".to_string());
            lines.push("Step: 0.1A".to_string());
        }
        SettingField::CliAlarmTemperature => {
            lines.push("Use Left/Right to change value.".to_string());
            lines.push(base_text);
            lines.push("Range: 40-100".to_string());
            lines.push("Step: 1".to_string());
        }
        SettingField::CliAlarmBeepInterval => {
            lines.push("Use Left/Right to change value.".to_string());
            lines.push(base_text);
            lines.push("Range: 0.250-5.000s".to_string());
            lines.push("Step: 0.250s".to_string());
        }
        SettingField::DaemonUpdateInterval => {
            lines.push("Use Left/Right to change value.".to_string());
            lines.push(base_text);
            lines.push("Range: 0.250-3.000s".to_string());
            lines.push("Step: 0.250s".to_string());
        }
        SettingField::DaemonTemperatureUnit => {
            lines.push("Use Left/Right to change value.".to_string());
            lines.push(base_text);
            lines.push("Options: C/F".to_string());
            lines.push("Step: toggle".to_string());
        }
        SettingField::DaemonDecimalPlaces => {
            lines.push("Use Left/Right to change value.".to_string());
            lines.push(base_text);
            lines.push("Range: 0-3".to_string());
            lines.push("Step: 1".to_string());
        }
        SettingField::DaemonDevice => {
            lines.push("Read-only. Change in config file.".to_string());
        }
        SettingField::DaemonLogLevel => {
            lines.push("Use Left/Right to change value.".to_string());
            lines.push(base_text);
            lines.push("Options: error/warn/info/debug/trace".to_string());
            lines.push("Step: next/prev".to_string());
        }
    }

    Some(lines)
}
fn wrap_hint_lines(text: &str, inner_width: usize) -> Vec<String> {
    let content_width = inner_width.saturating_sub(4);
    if content_width == 0 {
        return vec![String::new()];
    }
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let candidate = if current.is_empty() {
            word.to_string()
        } else {
            format!("{} {}", current, word)
        };
        if visual_width(&candidate) <= content_width {
            current = candidate;
        } else {
            if !current.is_empty() {
                lines.push(current.clone());
            }
            if visual_width(word) > content_width {
                let trimmed = trim_to_visual_width(word, content_width);
                lines.push(trimmed);
                current.clear();
            } else {
                current = word.to_string();
            }
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

fn wrap_change_lines(text: &str, inner_width: usize) -> Vec<String> {
    let content_width = inner_width.saturating_sub(4);
    if content_width == 0 {
        return vec![String::new()];
    }
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let candidate = if current.is_empty() {
            word.to_string()
        } else {
            format!("{} {}", current, word)
        };
        if visual_width(&candidate) <= content_width {
            current = candidate;
        } else {
            if !current.is_empty() {
                lines.push(pad_right_visual(&current, content_width));
            }
            if visual_width(word) > content_width {
                let trimmed = trim_to_visual_width(word, content_width);
                lines.push(pad_right_visual(&trimmed, content_width));
                current.clear();
            } else {
                current = word.to_string();
            }
        }
    }
    if !current.is_empty() {
        lines.push(pad_right_visual(&current, content_width));
    }
    if lines.is_empty() {
        lines.push(pad_right_visual("", content_width));
    }
    lines
}

fn render_bottom_controls(term_width: usize, status: Option<String>) -> Vec<String> {
    if term_width < 4 {
        return Vec::new();
    }
    let inner_width = term_width - 2;
    let col_width = inner_width / 3;
    let remainder = inner_width % 3;
    let col_widths = [
        col_width + if remainder > 0 { 1 } else { 0 },
        col_width + if remainder > 1 { 1 } else { 0 },
        col_width,
    ];

    let labels = ["Q Quit", "S Settings", "H Help"];
    let letters = ['Q', 'S', 'H'];
    let mut columns: Vec<String> = Vec::new();
    for i in 0..3 {
        let padded = pad_center_visual(labels[i], col_widths[i]);
        columns.push(invert_action_letter(&padded, letters[i]));
    }
    let content = columns.join("");
    let mut lines = Vec::new();
    lines.push(format!("┌{}┐", "─".repeat(inner_width)));
    lines.push(format!("│{}│", content));
    lines.push(format!("└{}┘", "─".repeat(inner_width)));

    if let Some(status_text) = status {
        let trimmed = trim_to_visual_width(&format!("STATUS: {}", status_text), inner_width);
        let padded = pad_center_visual(&trimmed, inner_width);
        lines.push(String::new());
        lines.push(format!("┌{}┐", "─".repeat(inner_width)));
        lines.push(format!("│{}│", padded));
        lines.push(format!("└{}┘", "─".repeat(inner_width)));
    }

    lines
}

// ============================================================================
// Display - live mode with graphs and alarms
// ============================================================================

/// Draw current bars (with dots and without dots)
fn draw_current_bars(current: f64, max_amps: f64, width: usize) -> (String, String) {
    let ratio = (current / max_amps).min(1.0);
    let filled = ((ratio * width as f64) as usize).max(if current > 0.0 { 1 } else { 0 });
    let empty = width.saturating_sub(filled);
    let with_dots = format!("{}{}", "█".repeat(filled), "·".repeat(empty));
    let no_dots = format!("{}{}", "█".repeat(filled), " ".repeat(empty));
    (with_dots, no_dots)
}

/// Draw 2-row braille graph for history
/// Returns (top_row, mid_row)
fn draw_history_2rows(history: &[f64], width: usize, max_val: f64) -> (String, String) {
    let mut top = String::new();
    let mut mid = String::new();

    if history.is_empty() || width == 0 {
        return (" ".repeat(width), " ".repeat(width));
    }

    // Take last `width` points
    let start = history.len().saturating_sub(width);
    let data = &history[start..];

    // Left padding if not enough data
    let padding = width.saturating_sub(data.len());
    top.push_str(&" ".repeat(padding));
    mid.push_str(&" ".repeat(padding));

    for &val in data {
        let ratio = (val / max_val).min(1.0).max(0.0);
        let level = (ratio * 8.0).round() as u8;

        // Fill from bottom to top across 8 levels (4 dots per row)
        // 0..4 fills mid row, 5..8 fills top row while mid stays full
        let (t, m) = match level {
            0 => (' ', ' '),
            1 => (' ', '⣀'),
            2 => (' ', '⣤'),
            3 => (' ', '⣶'),
            4 => (' ', '⣿'),
            5 => ('⣀', '⣿'),
            6 => ('⣤', '⣿'),
            7 => ('⣶', '⣿'),
            _ => ('⣿', '⣿'),
        };

        top.push(t);
        mid.push(m);
    }

    (top, mid)
}

fn live_mode(
    config: &mut CliConfig,
    runtime_dir: &str,
    decimal_places: u8,
    daemon_update_interval: f64,
) {
    let mut stdout = io::stdout();
    if enable_raw_mode().is_err() {
        eprintln!("Failed to enable terminal raw mode");
        return;
    }
    if execute!(stdout, EnterAlternateScreen).is_err() {
        let _ = disable_raw_mode();
        eprintln!("Failed to enter alternate screen");
        return;
    }
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = match Terminal::new(backend) {
        Ok(t) => t,
        Err(e) => {
            let _ = disable_raw_mode();
            eprintln!("Failed to init terminal: {}", e);
            return;
        }
    };

    let (cli_settings, daemon_settings) = load_settings_for_ui(runtime_dir);
    let mut ui = UiState::new(daemon_settings);
    ui.cli_settings = cli_settings.clone();
    ui.cli_settings_applied = cli_settings;
    ui.daemon_settings_applied = ui.daemon_settings.clone();

    // History for graphs: 6 pins + 1 total
    let mut history: Vec<Vec<f64>> = vec![Vec::new(); 7];
    let mut max_history_points = (HISTORY_SECONDS as f64 / config.interval) as usize;

    // Total max is 6x per-pin max
    let mut total_current_max = config.per_pin_current_max * 6.0;
    let mut last_interval = config.interval;
    let mut last_per_pin_current_max = config.per_pin_current_max;
    let mut daemon_update_interval = daemon_update_interval;
    let mut live_decimal_places = decimal_places;
    let cli_start = Instant::now();
    let mut last_energy_tick: Option<Instant> = None;
    let mut session_energy_wh = 0.0;
    let mut exit_requested = false;
    let mut last_alarm_beep: Option<Instant> = None;

    let run_result: Result<(), String> = (|| {
    loop {
        while let Some(key) = read_key_event(Duration::from_millis(0)).unwrap_or(None) {
            if ui.sudo_prompt.is_some() {
                let mut prompt = ui.sudo_prompt.take().unwrap();
                let mut keep_prompt = true;
                match key {
                    Key::Escape => {
                        let _ = fs::remove_file(&prompt.control_path);
                        ui.set_status("Sudo cancelled".to_string());
                        keep_prompt = false;
                    }
                    Key::Backspace => {
                        prompt.input.pop();
                        prompt.error = None;
                    }
                    Key::Enter => {
                        if prompt.input.is_empty() {
                            prompt.error = Some("Password required".to_string());
                        } else {
                            let result = run_sudo_control_with_password(&prompt.control_path, &prompt.input);
                            if result.is_ok() {
                                let _ = fs::remove_file(&prompt.control_path);
                                ui.daemon_settings_applied = ui.daemon_settings.clone();
                                daemon_update_interval = ui.daemon_settings.update_interval;
                                live_decimal_places = ui.daemon_settings.decimal_places;
                                ui.set_status("Restarting daemon...".to_string());
                                keep_prompt = false;
                            } else {
                                prompt.error = Some("Authentication failed".to_string());
                                prompt.input.clear();
                            }
                        }
                    }
                    Key::Char(c) => {
                        if !c.is_control() {
                            prompt.input.push(c);
                            prompt.error = None;
                        }
                    }
                    _ => {}
                }
                if keep_prompt {
                    ui.sudo_prompt = Some(prompt);
                }
                continue;
            }
            match ui.view {
                View::Live => match key {
                    Key::Char('q') | Key::Char('Q') | Key::Escape => {
                        ui.exit_return_view = ui.view;
                        ui.confirm_choice = ConfirmChoice::No;
                        ui.view = View::ConfirmExit;
                    }
                    Key::Char('s') | Key::Char('S') => {
                        let (cli_settings, daemon_settings) = load_settings_for_ui(runtime_dir);
                        ui.cli_settings = cli_settings.clone();
                        ui.cli_settings_applied = cli_settings;
                        ui.daemon_settings = daemon_settings.clone();
                        ui.daemon_settings_applied = daemon_settings;
                        ui.active_tab = SettingsTab::Cli;
                        ui.selected_index = 0;
                        ui.view = View::Settings;
                    }
                    Key::Char('h') | Key::Char('H') => {
                        ui.previous_view = ui.view;
                        ui.view = View::Help;
                    }
                    _ => {}
                },
                View::Settings => match key {
                    Key::Char('q') | Key::Char('Q') => {
                        if has_unsaved_changes(&ui) {
                            ui.confirm_changes_choice = ChangesChoice::Discard;
                            ui.view = View::ConfirmChanges;
                        } else {
                            ui.exit_return_view = ui.view;
                            ui.confirm_choice = ConfirmChoice::No;
                            ui.view = View::ConfirmExit;
                        }
                    }
                    Key::Char('b') | Key::Char('B') | Key::Escape => {
                        if has_unsaved_changes(&ui) {
                            ui.confirm_changes_choice = ChangesChoice::Discard;
                            ui.view = View::ConfirmChanges;
                        } else {
                            ui.view = View::Live;
                        }
                    }
                    Key::Char('h') | Key::Char('H') => {
                        ui.previous_view = ui.view;
                        ui.view = View::Help;
                    }
                    Key::Right => {
                        if ui.selected_index == 0 {
                            ui.active_tab = match ui.active_tab {
                                SettingsTab::Cli => SettingsTab::Daemon,
                                SettingsTab::Daemon => SettingsTab::Cli,
                            };
                            let max_index = settings_item_count(ui.active_tab);
                            if ui.selected_index > max_index {
                                ui.selected_index = max_index;
                            }
                        } else if let Some(field) = active_setting_field(ui.active_tab, ui.selected_index - 1) {
                            let _ = apply_setting_delta(&mut ui, field, 1);
                        }
                    }
                    Key::Char('j') | Key::Down => {
                        let max_index = settings_item_count(ui.active_tab);
                        if ui.selected_index < max_index {
                            ui.selected_index += 1;
                        }
                    }
                    Key::Char('k') | Key::Up => {
                        if ui.selected_index > 0 {
                            ui.selected_index -= 1;
                        }
                    }
                    Key::Left => {
                        if ui.selected_index == 0 {
                            ui.active_tab = match ui.active_tab {
                                SettingsTab::Cli => SettingsTab::Daemon,
                                SettingsTab::Daemon => SettingsTab::Cli,
                            };
                            let max_index = settings_item_count(ui.active_tab);
                            if ui.selected_index > max_index {
                                ui.selected_index = max_index;
                            }
                        } else if let Some(field) = active_setting_field(ui.active_tab, ui.selected_index - 1) {
                            let _ = apply_setting_delta(&mut ui, field, -1);
                        }
                    }
                    Key::Enter | Key::Char('a') | Key::Char('A') => {
                        match apply_all_changes(&mut ui, config, runtime_dir, &mut daemon_update_interval) {
                            Ok(ApplyOutcome::Applied(report)) => {
                                if !report.applied {
                                    ui.set_status("No changes to apply".to_string());
                                } else if report.daemon_restarted {
                                    ui.set_status("Restarting daemon...".to_string());
                                    live_decimal_places = ui.daemon_settings.decimal_places;
                                } else {
                                    ui.set_status("Applied changes".to_string());
                                }
                            }
                            Ok(ApplyOutcome::NeedsSudo) => {}
                            Err(err) => ui.set_status(err),
                        }
                    }
                    _ => {}
                },
                View::Help => match key {
                    Key::Char('h') | Key::Char('H') | Key::Escape | Key::Char('b') | Key::Char('B') => {
                        ui.view = ui.previous_view;
                    }
                    Key::Char('s') | Key::Char('S') => {
                        let (cli_settings, daemon_settings) = load_settings_for_ui(runtime_dir);
                        ui.cli_settings = cli_settings.clone();
                        ui.cli_settings_applied = cli_settings;
                        ui.daemon_settings = daemon_settings.clone();
                        ui.daemon_settings_applied = daemon_settings;
                        ui.active_tab = SettingsTab::Cli;
                        ui.selected_index = 0;
                        ui.view = View::Settings;
                    }
                    Key::Char('q') | Key::Char('Q') => {
                        ui.exit_return_view = ui.view;
                        ui.confirm_choice = ConfirmChoice::No;
                        ui.view = View::ConfirmExit;
                    }
                    _ => {}
                },
                View::ConfirmExit => match key {
                    Key::Char('y') | Key::Char('Y') => exit_requested = true,
                    Key::Char('n') | Key::Char('N') | Key::Escape => ui.view = ui.exit_return_view,
                    Key::Left | Key::Right | Key::Tab => {
                        ui.confirm_choice = match ui.confirm_choice {
                            ConfirmChoice::Yes => ConfirmChoice::No,
                            ConfirmChoice::No => ConfirmChoice::Yes,
                        };
                    }
                    Key::Enter => {
                        match ui.confirm_choice {
                            ConfirmChoice::Yes => exit_requested = true,
                            ConfirmChoice::No => ui.view = ui.exit_return_view,
                        }
                    }
                    _ => {}
                },
                View::ConfirmChanges => match key {
                    Key::Left | Key::Right | Key::Tab => {
                        ui.confirm_changes_choice = match ui.confirm_changes_choice {
                            ChangesChoice::Apply => ChangesChoice::Discard,
                            ChangesChoice::Discard => ChangesChoice::Apply,
                        };
                    }
                    Key::Enter => match ui.confirm_changes_choice {
                        ChangesChoice::Apply => {
                            match apply_all_changes(&mut ui, config, runtime_dir, &mut daemon_update_interval) {
                                Ok(ApplyOutcome::Applied(report)) => {
                                    if !report.applied {
                                        ui.set_status("No changes to apply".to_string());
                                    } else if report.daemon_restarted {
                                        ui.set_status("Restarting daemon...".to_string());
                                        live_decimal_places = ui.daemon_settings.decimal_places;
                                    } else {
                                        ui.set_status("Applied changes".to_string());
                                    }
                                    ui.view = View::Live;
                                }
                                Ok(ApplyOutcome::NeedsSudo) => {
                                    ui.view = View::Settings;
                                }
                                Err(err) => {
                                    ui.set_status(err);
                                    ui.view = View::Live;
                                }
                            }
                        }
                        ChangesChoice::Discard => {
                            discard_changes(&mut ui);
                            ui.view = View::Live;
                        }
                    },
                    _ => {}
                },
            }
        }

        if exit_requested {
            break;
        }

        let term_width = terminal.size().map(|r| r.width as usize).unwrap_or(120);
        if !matches!(ui.view, View::Live) {
            let frame_string = match ui.view {
                View::Settings => render_settings_view_string(&ui, term_width),
                View::Help => render_help_view_string(runtime_dir, term_width),
                View::ConfirmChanges => render_confirm_changes_string(&ui, term_width),
                View::ConfirmExit => render_confirm_exit_string(&ui, term_width),
                View::Live => String::new(),
            };
            let text = frame_string.clone().into_text().unwrap_or_else(|_| Text::from(frame_string));
            let _ = terminal.draw(|f| {
                let area = f.area();
                f.render_widget(Paragraph::new(text), area);
            });
            thread::sleep(Duration::from_millis(100));
            continue;
        }

        if (config.interval - last_interval).abs() > 1e-9 {
            max_history_points = (HISTORY_SECONDS as f64 / config.interval) as usize;
            for series in &mut history {
                if series.len() > max_history_points {
                    let excess = series.len() - max_history_points;
                    series.drain(0..excess);
                }
            }
            last_interval = config.interval;
        }

        if (config.per_pin_current_max - last_per_pin_current_max).abs() > 1e-9 {
            for series in &mut history {
                series.clear();
            }
            total_current_max = config.per_pin_current_max * 6.0;
            last_per_pin_current_max = config.per_pin_current_max;
        }

        let mut frame_output = String::new();
        let mut emit = |line: String| {
            frame_output.push_str(&line);
            frame_output.push('\n');
        };
        
        let data = match read_sensor_data(runtime_dir) {
            Some(d) => d,
            None => {
                thread::sleep(Duration::from_millis(200));
                continue;
            }
        };

        let now = Instant::now();
        if let Some(prev) = last_energy_tick {
            let dt = now.duration_since(prev).as_secs_f64();
            session_energy_wh += data.total_power * dt / 3600.0;
        }
        last_energy_tick = Some(now);

        // Update history
        for (i, pin) in data.pins.iter().enumerate() {
            history[i].push(pin.current);
            if history[i].len() > max_history_points {
                history[i].remove(0);
            }
        }
        history[6].push(data.total_current);
        if history[6].len() > max_history_points {
            history[6].remove(0);
        }

        // Calculate current difference (for alarm)
        let currents: Vec<f64> = data.pins.iter().map(|p| p.current).collect();
        let min_current = currents.iter().cloned().fold(f64::INFINITY, f64::min);
        let max_current = currents.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        let current_diff = max_current - min_current;
        let min_pin = currents.iter().position(|&c| (c - min_current).abs() < 0.001).unwrap_or(0) + 1;
        let max_pin = currents.iter().position(|&c| (c - max_current).abs() < 0.001).unwrap_or(0) + 1;

        let stats_min_col = 22;
        let stats_min_total = stats_min_col * 4;
        let stats_inner_width = term_width.saturating_sub(5);
        let (col_stats_1, col_stats_2, col_stats_3, col_stats_4) = if stats_inner_width >= stats_min_total {
            let mut col1 = stats_min_col;
            let mut col2 = stats_min_col;
            let mut col3 = stats_min_col;
            let mut col4 = stats_min_col;
            let extra = stats_inner_width - stats_min_total;
            let cols = [&mut col1, &mut col2, &mut col3, &mut col4];
            for i in 0..extra {
                *cols[i % cols.len()] += 1;
            }
            (col1, col2, col3, col4)
        } else {
            let base = stats_inner_width / 4;
            let remainder = stats_inner_width % 4;
            (
                base + if remainder > 0 { 1 } else { 0 },
                base + if remainder > 1 { 1 } else { 0 },
                base + if remainder > 2 { 1 } else { 0 },
                base,
            )
        };

        let render_stats_cell = |content: &str, width: usize| -> String {
            if width == 0 {
                return String::new();
            }
            if width <= 4 {
                return pad_center_visual(content, width);
            }
            let inner_width = width.saturating_sub(4);
            let inner = pad_center_visual(content, inner_width);
            format!("  {}  ", inner)
        };

        let cli_interval_text = format!(
            "CLI refresh: {}s",
            format_number(config.interval, live_decimal_places)
        );
        let daemon_interval_text = format!(
            "DAEMON refresh: {}s",
            format_number(daemon_update_interval, live_decimal_places)
        );
        let uptime = now.duration_since(cli_start);
        let uptime_text = format!(
            "WIREVIEW uptime: {:02}:{:02}:{:02}",
            uptime.as_secs() / 3600,
            (uptime.as_secs() % 3600) / 60,
            uptime.as_secs() % 60
        );
        let session_energy_text = format!("POWER used: {}", format_energy(session_energy_wh, live_decimal_places));

        emit(format!(
            "┌{}┬{}┬{}┬{}┐",
            "─".repeat(col_stats_1),
            "─".repeat(col_stats_2),
            "─".repeat(col_stats_3),
            "─".repeat(col_stats_4)
        ));
        emit(format!(
            "│{}│{}│{}│{}│",
            render_stats_cell(&cli_interval_text, col_stats_1),
            render_stats_cell(&daemon_interval_text, col_stats_2),
            render_stats_cell(&uptime_text, col_stats_3),
            render_stats_cell(&session_energy_text, col_stats_4)
        ));
        emit(format!(
            "└{}┴{}┴{}┴{}┘",
            "─".repeat(col_stats_1),
            "─".repeat(col_stats_2),
            "─".repeat(col_stats_3),
            "─".repeat(col_stats_4)
        ));
        emit("".to_string());
        
        // Fixed widths for columns
        let bar_width = 20;
        let col_pin = 5;
        let col_power = 12;
        let col_voltage = 12;
        let current_col_width: usize = 32;
        let fixed_cols = col_pin + col_power + col_voltage + current_col_width + 6;
        let history_width = term_width.saturating_sub(fixed_cols);
        
        // ═══════════════════════════════════════════════════════════════════
        // BOX 1: Pin data (no right border)
        // ═══════════════════════════════════════════════════════════════════
        
        // Header row
        emit(format!(
            "┌{}┬{}┬{}┬{}┬{}",
            "─".repeat(col_pin),
            "─".repeat(col_power),
            "─".repeat(col_voltage),
            "─".repeat(current_col_width),
            "─".repeat(history_width)
        ));
        
        let current_header = format!("Current (0-{}A)", config.per_pin_current_max as i32);
        let history_header = "Current History";
        let pin_header_cell = format!("{:^width$}", "PIN", width = col_pin);
        let power_header_cell = format!("{:^width$}", "Power", width = col_power);
        let voltage_header_cell = format!("{:^width$}", "Voltage", width = col_voltage);
        let current_header_cell = format!("{:^width$}", current_header, width = current_col_width);
        let history_header_cell = format!("{:^width$}", history_header, width = history_width);
        emit(format!(
            "│{}│{}│{}│{}│{}",
            pin_header_cell,
            power_header_cell,
            voltage_header_cell,
            current_header_cell,
            history_header_cell
        ));
        
        emit(format!(
            "├{}┼{}┼{}┼{}┼{}",
            "─".repeat(col_pin),
            "─".repeat(col_power),
            "─".repeat(col_voltage),
            "─".repeat(current_col_width),
            "─".repeat(history_width)
        ));

        // Pin data (6 pins)
        for (i, pin) in data.pins.iter().enumerate() {
            let (bar, bar_fill) = draw_current_bars(pin.current, config.per_pin_current_max, bar_width);
            let current_value = format_value(pin.current, "A", live_decimal_places);
            let current_mid = render_current_cell(
                &bar,
                Some(&current_value),
                current_col_width,
                bar_width,
            );
            let current_empty = render_current_cell(&bar_fill, None, current_col_width, bar_width);
            let (hist_top, hist_mid) = draw_history_2rows(&history[i], history_width, config.per_pin_current_max);
            
            let pin_cell = format!("{:^width$}", i + 1, width = col_pin);
            let power_cell = pad_cell_right(&format_value(pin.power, "W", live_decimal_places), col_power);
            let voltage_cell = pad_cell_right(&format_value(pin.voltage, "V", live_decimal_places), col_voltage);
            let empty_pin = " ".repeat(col_pin);
            let empty_power = " ".repeat(col_power);
            let empty_voltage = " ".repeat(col_voltage);

            // Row 1 (top)
            emit(format!(
                "│{}│{}│{}│{}│{}",
                empty_pin,
                empty_power,
                empty_voltage,
                current_empty,
                hist_top
            ));
            // Row 2 (middle - with data)
            emit(format!(
                "│{}│{}│{}│{}│{}",
                pin_cell,
                power_cell,
                voltage_cell,
                current_mid,
                hist_mid
            ));
            
            // Separator between pins
            emit(format!(
                "├{}┼{}┼{}┼{}┼{}",
                "─".repeat(col_pin),
                "─".repeat(col_power),
                "─".repeat(col_voltage),
                "─".repeat(current_col_width),
                "─".repeat(history_width)
            ));
        }

        // Total row (uses 6x scale)
        let (total_bar, total_bar_fill) = draw_current_bars(data.total_current, total_current_max, bar_width);
        let total_current_value = format_value(data.total_current, "A", live_decimal_places);
        let total_current_mid = render_current_cell(
            &total_bar,
            Some(&total_current_value),
            current_col_width,
            bar_width,
        );
        let total_current_empty = render_current_cell(&total_bar_fill, None, current_col_width, bar_width);
        let (tot_top, tot_mid) = draw_history_2rows(&history[6], history_width, total_current_max);
        
        let total_pin_cell = format!("{:^width$}", "TOT", width = col_pin);
            let total_power_cell = pad_cell_right(&format_value(data.total_power, "W", live_decimal_places), col_power);
            let total_voltage_cell = pad_cell_right(&format_value(data.total_voltage, "V", live_decimal_places), col_voltage);
        let empty_pin = " ".repeat(col_pin);
        let empty_power = " ".repeat(col_power);
        let empty_voltage = " ".repeat(col_voltage);

        emit(format!(
            "│{}│{}│{}│{}│{}",
            empty_pin,
            empty_power,
            empty_voltage,
            total_current_empty,
            tot_top
        ));
        emit(format!(
            "│{}│{}│{}│{}│{}",
            total_pin_cell,
            total_power_cell,
            total_voltage_cell,
            total_current_mid,
            tot_mid
        ));
        
        // Bottom border of Box 2
        emit(format!(
            "└{}┴{}┴{}┴{}┴{}",
            "─".repeat(col_pin),
            "─".repeat(col_power),
            "─".repeat(col_voltage),
            "─".repeat(current_col_width),
            "─".repeat(history_width)
        ));
        emit("".to_string());

        // ═══════════════════════════════════════════════════════════════════
        // BOX 2: Temperatures and Alarms (new layout)
        // ═══════════════════════════════════════════════════════════════════

        let temp_alarm_value = if data.temp_unit == "°F" && (config.alarm_temperature - default_alarm_temperature()).abs() < 0.0001 {
            celsius_to_fahrenheit(config.alarm_temperature)
        } else {
            config.alarm_temperature
        };
        let temp_alarm_triggered = data.temp_in
            .max(data.temp_out)
            .max(data.temp_ts1)
            .max(data.temp_ts2)
            >= temp_alarm_value;

        let (max_temp_sensor, max_temp_value) = {
            let mut max_label = "T-In";
            let mut max_value = data.temp_in;
            if data.temp_out > max_value { max_label = "T-Out"; max_value = data.temp_out; }
            if data.temp_ts1 > max_value { max_label = "TS1"; max_value = data.temp_ts1; }
            if data.temp_ts2 > max_value { max_label = "TS2"; max_value = data.temp_ts2; }
            (max_label, max_value)
        };

        let power_alarm_triggered = data.total_power >= config.alarm_power;
        let diff_alarm_triggered = current_diff >= config.alarm_current_diff;
        let any_alarm_triggered = temp_alarm_triggered || power_alarm_triggered || diff_alarm_triggered;

        if any_alarm_triggered {
            let interval = config.alarm_beep_interval.max(1.0);
            let should_beep = last_alarm_beep
                .map(|t| t.elapsed().as_secs_f64() >= interval)
                .unwrap_or(true);
            if should_beep {
                let _ = execute!(terminal.backend_mut(), crossterm::style::Print("\x07"));
                last_alarm_beep = Some(Instant::now());
            }
        } else {
            last_alarm_beep = None;
        }

        let invert = |text: String, active: bool| -> String {
            if active {
                format!("\x1b[7m{}\x1b[0m", text)
            } else {
                text
            }
        };

        let render_cell = |content: &str, width: usize, active: bool| -> String {
            if width == 0 {
                return String::new();
            }
            if width <= 4 {
                return invert(pad_right_visual(content, width), active);
            }
            let inner_width = width.saturating_sub(4);
            let inner = pad_right_visual(content, inner_width);
            invert(format!("  {}  ", inner), active)
        };

        let label_value_line = |label: &str, value: &str, inner_width: usize| -> String {
            let label_width = visual_width(label);
            if inner_width <= label_width + 1 {
                return trim_to_visual_width(&format!("{} {}", label, value), inner_width);
            }
            let available_value = inner_width.saturating_sub(label_width + 1);
            let value_trimmed = trim_to_visual_width(value, available_value);
            let value_width = visual_width(&value_trimmed);
            let gap = inner_width.saturating_sub(label_width + value_width);
            format!("{}{}{}", label, " ".repeat(gap), value_trimmed)
        };

        let label_value_line_min_gap = |label: &str, value: &str, inner_width: usize, min_gap: usize| -> String {
            let label_width = visual_width(label);
            if inner_width <= label_width + 1 {
                return trim_to_visual_width(&format!("{} {}", label, value), inner_width);
            }
            let available_value = inner_width.saturating_sub(label_width + min_gap);
            if available_value == 0 {
                return trim_to_visual_width(label, inner_width);
            }
            let value_trimmed = trim_to_visual_width(value, available_value);
            let value_width = visual_width(&value_trimmed);
            let gap = inner_width.saturating_sub(label_width + value_width);
            format!("{}{}{}", label, " ".repeat(gap), value_trimmed)
        };

        let sensor_pair_line = |label1: &str, value1: &str, label2: &str, value2: &str, inner_width: usize, min_gap: usize| -> String {
            let label1_width = visual_width(label1);
            let label2_width = visual_width(label2);
            let base_width = label1_width + label2_width + 2;
            if inner_width <= base_width + min_gap {
                return trim_to_visual_width(&format!("{} {} {} {}", label1, value1, label2, value2), inner_width);
            }
            let available = inner_width.saturating_sub(base_width + min_gap);
            let value1_width = visual_width(value1);
            let value2_width = visual_width(value2);
            let total_value_width = value1_width + value2_width;
            let mut value1_max = if total_value_width == 0 { 0 } else { (available * value1_width) / total_value_width };
            let mut value2_max = available.saturating_sub(value1_max);
            if value1_max == 0 && available > 0 { value1_max = 1; value2_max = available.saturating_sub(1); }
            if value2_max == 0 && available > 0 { value2_max = 1; value1_max = available.saturating_sub(1); }
            let value1_trimmed = trim_to_visual_width(value1, value1_max);
            let value2_trimmed = trim_to_visual_width(value2, value2_max);
            let left = format!("{} {}", label1, value1_trimmed);
            let right = format!("{} {}", label2, value2_trimmed);
            let left_width = visual_width(&left);
            let right_width = visual_width(&right);
            if inner_width <= left_width + right_width {
                return trim_to_visual_width(&format!("{} {}", left, right), inner_width);
            }
            let gap = inner_width.saturating_sub(left_width + right_width).max(min_gap);
            format!("{}{}{}", left, " ".repeat(gap), right)
        };

        let temp_label_left_width = visual_width("T-Out:").max(visual_width("T-In:"));
        let temp_label_right_width = visual_width("TS2:").max(visual_width("TS1:"));
        let temp_in_value = format_value(data.temp_in, &data.temp_unit, live_decimal_places);
        let temp_out_value = format_value(data.temp_out, &data.temp_unit, live_decimal_places);
        let temp_ts1_value = format_value(data.temp_ts1, &data.temp_unit, live_decimal_places);
        let temp_ts2_value = format_value(data.temp_ts2, &data.temp_unit, live_decimal_places);
        let temp_limit_value = format_value(temp_alarm_value, &data.temp_unit, live_decimal_places);
        let max_temp_value_str = format_value(max_temp_value, &data.temp_unit, live_decimal_places);
        let power_threshold_value = format_value(config.alarm_power, "W", live_decimal_places);
        let diff_threshold_value = format_value(config.alarm_current_diff, "A", live_decimal_places);
        let power_current_value = format_value(data.total_power, "W", live_decimal_places);
        let diff_current_value = format_value(current_diff, "A", live_decimal_places);

        let header_temp = "Temperatures:";
        let header_power = "Power Limit";
        let diff_label = "MAX Difference";
        let diff_value = format!("(Pin{} ↔ Pin{})", min_pin, max_pin);

        let min_col_temp = 39;
        let min_col_temp_alarm = 33;
        let min_col_power = 26;
        let min_col_diff = 33;
        let min_total = min_col_temp + min_col_temp_alarm + min_col_power + min_col_diff;
        let inner_width_full = term_width.saturating_sub(5);

        if inner_width_full >= min_total {
            let mut col_temp = min_col_temp;
            let mut col_temp_alarm = min_col_temp_alarm;
            let mut col_power = min_col_power;
            let mut col_diff = min_col_diff;
            let extra = inner_width_full - min_total;
            let cols = [&mut col_temp, &mut col_temp_alarm, &mut col_power, &mut col_diff];
            for i in 0..extra {
                *cols[i % cols.len()] += 1;
            }

            let temp_inner = col_temp.saturating_sub(4);
            let temp_alarm_inner = col_temp_alarm.saturating_sub(4);
            let power_inner = col_power.saturating_sub(4);
            let diff_inner = col_diff.saturating_sub(4);

            let temp_label_left_in = pad_right_visual("T-In:", temp_label_left_width);
            let temp_label_left_out = pad_right_visual("T-Out:", temp_label_left_width);
            let temp_label_right_ts1 = pad_right_visual("TS1:", temp_label_right_width);
            let temp_label_right_ts2 = pad_right_visual("TS2:", temp_label_right_width);

            let header_temp_alarm = label_value_line("Temperature Limit:", &temp_limit_value, temp_alarm_inner);
            let header_diff = label_value_line_min_gap(diff_label, &diff_value, diff_inner, 3);
            let temp_line_1 = sensor_pair_line(
                &temp_label_left_in,
                &temp_in_value,
                &temp_label_right_ts1,
                &temp_ts1_value,
                temp_inner,
                3,
            );
            let temp_line_2 = sensor_pair_line(
                &temp_label_left_out,
                &temp_out_value,
                &temp_label_right_ts2,
                &temp_ts2_value,
                temp_inner,
                3,
            );
            let temp_alarm_line_1 = label_value_line("Sensor:", max_temp_sensor, temp_alarm_inner);
            let power_line_1 = label_value_line("Threshold:", &power_threshold_value, power_inner);
            let diff_line_1 = label_value_line("Threshold:", &diff_threshold_value, diff_inner);

            let temp_alarm_line_2 = label_value_line("MAX Temperature:", &max_temp_value_str, temp_alarm_inner);
            let power_line_2 = label_value_line("Current:", &power_current_value, power_inner);
            let diff_line_2 = label_value_line("Current:", &diff_current_value, diff_inner);

            emit(format!(
                "┌{}┬{}┬{}┬{}┐",
                "─".repeat(col_temp),
                "─".repeat(col_temp_alarm),
                "─".repeat(col_power),
                "─".repeat(col_diff)
            ));

            emit(format!(
                "│{}│{}│{}│{}│",
                render_cell("", col_temp, false),
                render_cell("", col_temp_alarm, temp_alarm_triggered),
                render_cell("", col_power, power_alarm_triggered),
                render_cell("", col_diff, diff_alarm_triggered)
            ));

            emit(format!(
                "│{}│{}│{}│{}│",
                render_cell(header_temp, col_temp, false),
                render_cell(&header_temp_alarm, col_temp_alarm, temp_alarm_triggered),
                render_cell(header_power, col_power, power_alarm_triggered),
                render_cell(&header_diff, col_diff, diff_alarm_triggered)
            ));

            emit(format!(
                "│{}│{}│{}│{}│",
                render_cell("", col_temp, false),
                render_cell("", col_temp_alarm, temp_alarm_triggered),
                render_cell("", col_power, power_alarm_triggered),
                render_cell("", col_diff, diff_alarm_triggered)
            ));

            emit(format!(
                "│{}│{}│{}│{}│",
                render_cell(&temp_line_1, col_temp, false),
                render_cell(&temp_alarm_line_1, col_temp_alarm, temp_alarm_triggered),
                render_cell(&power_line_1, col_power, power_alarm_triggered),
                render_cell(&diff_line_1, col_diff, diff_alarm_triggered)
            ));

            emit(format!(
                "│{}│{}│{}│{}│",
                render_cell("", col_temp, false),
                render_cell("", col_temp_alarm, temp_alarm_triggered),
                render_cell("", col_power, power_alarm_triggered),
                render_cell("", col_diff, diff_alarm_triggered)
            ));

            emit(format!(
                "│{}│{}│{}│{}│",
                render_cell(&temp_line_2, col_temp, false),
                render_cell(&temp_alarm_line_2, col_temp_alarm, temp_alarm_triggered),
                render_cell(&power_line_2, col_power, power_alarm_triggered),
                render_cell(&diff_line_2, col_diff, diff_alarm_triggered)
            ));

            emit(format!(
                "│{}│{}│{}│{}│",
                render_cell("", col_temp, false),
                render_cell("", col_temp_alarm, temp_alarm_triggered),
                render_cell("", col_power, power_alarm_triggered),
                render_cell("", col_diff, diff_alarm_triggered)
            ));

            emit(format!(
                "└{}┴{}┴{}┴{}┘",
                "─".repeat(col_temp),
                "─".repeat(col_temp_alarm),
                "─".repeat(col_power),
                "─".repeat(col_diff)
            ));
        } else {
            let col_temp_full = term_width.saturating_sub(2);
            let temp_inner = col_temp_full.saturating_sub(4);
            let temp_label_left_in = pad_right_visual("T-In:", temp_label_left_width);
            let temp_label_left_out = pad_right_visual("T-Out:", temp_label_left_width);
            let temp_label_right_ts1 = pad_right_visual("TS1:", temp_label_right_width);
            let temp_label_right_ts2 = pad_right_visual("TS2:", temp_label_right_width);
            let temp_line_1 = sensor_pair_line(
                &temp_label_left_in,
                &temp_in_value,
                &temp_label_right_ts1,
                &temp_ts1_value,
                temp_inner,
                3,
            );
            let temp_line_2 = sensor_pair_line(
                &temp_label_left_out,
                &temp_out_value,
                &temp_label_right_ts2,
                &temp_ts2_value,
                temp_inner,
                3,
            );

            emit(format!(
                "┌{}┐",
                "─".repeat(col_temp_full)
            ));
            emit(format!(
                "│{}│",
                render_cell("", col_temp_full, false)
            ));
            emit(format!(
                "│{}│",
                render_cell(header_temp, col_temp_full, false)
            ));
            emit(format!(
                "│{}│",
                render_cell("", col_temp_full, false)
            ));
            emit(format!(
                "│{}│",
                render_cell(&temp_line_1, col_temp_full, false)
            ));
            emit(format!(
                "│{}│",
                render_cell("", col_temp_full, false)
            ));
            emit(format!(
                "│{}│",
                render_cell(&temp_line_2, col_temp_full, false)
            ));
            emit(format!(
                "│{}│",
                render_cell("", col_temp_full, false)
            ));
            emit(format!(
                "└{}┘",
                "─".repeat(col_temp_full)
            ));

            let min_alarm_total = min_col_temp_alarm + min_col_power + min_col_diff;
            let inner_alarm_width = term_width.saturating_sub(4);

            if inner_alarm_width >= min_alarm_total {
                let mut col_temp_alarm = min_col_temp_alarm;
                let mut col_power = min_col_power;
                let mut col_diff = min_col_diff;
                let extra = inner_alarm_width - min_alarm_total;
                let cols = [&mut col_temp_alarm, &mut col_power, &mut col_diff];
                for i in 0..extra {
                    *cols[i % cols.len()] += 1;
                }

                let temp_alarm_inner = col_temp_alarm.saturating_sub(4);
                let power_inner = col_power.saturating_sub(4);
                let diff_inner = col_diff.saturating_sub(4);
                let header_temp_alarm = label_value_line("Temperature Limit:", &temp_limit_value, temp_alarm_inner);
                let header_diff = label_value_line_min_gap(diff_label, &diff_value, diff_inner, 3);
                let temp_alarm_line_1 = label_value_line("Sensor:", max_temp_sensor, temp_alarm_inner);
                let temp_alarm_line_2 = label_value_line("MAX Temperature:", &max_temp_value_str, temp_alarm_inner);
                let power_line_1 = label_value_line("Threshold:", &power_threshold_value, power_inner);
                let power_line_2 = label_value_line("Current:", &power_current_value, power_inner);
                let diff_line_1 = label_value_line("Threshold:", &diff_threshold_value, diff_inner);
                let diff_line_2 = label_value_line("Current:", &diff_current_value, diff_inner);

                emit(format!(
                    "┌{}┬{}┬{}┐",
                    "─".repeat(col_temp_alarm),
                    "─".repeat(col_power),
                    "─".repeat(col_diff)
                ));

                emit(format!(
                    "│{}│{}│{}│",
                    render_cell("", col_temp_alarm, temp_alarm_triggered),
                    render_cell("", col_power, power_alarm_triggered),
                    render_cell("", col_diff, diff_alarm_triggered)
                ));

                emit(format!(
                    "│{}│{}│{}│",
                    render_cell(&header_temp_alarm, col_temp_alarm, temp_alarm_triggered),
                    render_cell(header_power, col_power, power_alarm_triggered),
                    render_cell(&header_diff, col_diff, diff_alarm_triggered)
                ));

                emit(format!(
                    "│{}│{}│{}│",
                    render_cell("", col_temp_alarm, temp_alarm_triggered),
                    render_cell("", col_power, power_alarm_triggered),
                    render_cell("", col_diff, diff_alarm_triggered)
                ));

                emit(format!(
                    "│{}│{}│{}│",
                    render_cell(&temp_alarm_line_1, col_temp_alarm, temp_alarm_triggered),
                    render_cell(&power_line_1, col_power, power_alarm_triggered),
                    render_cell(&diff_line_1, col_diff, diff_alarm_triggered)
                ));

                emit(format!(
                    "│{}│{}│{}│",
                    render_cell("", col_temp_alarm, temp_alarm_triggered),
                    render_cell("", col_power, power_alarm_triggered),
                    render_cell("", col_diff, diff_alarm_triggered)
                ));

                emit(format!(
                    "│{}│{}│{}│",
                    render_cell(&temp_alarm_line_2, col_temp_alarm, temp_alarm_triggered),
                    render_cell(&power_line_2, col_power, power_alarm_triggered),
                    render_cell(&diff_line_2, col_diff, diff_alarm_triggered)
                ));

                emit(format!(
                    "│{}│{}│{}│",
                    render_cell("", col_temp_alarm, temp_alarm_triggered),
                    render_cell("", col_power, power_alarm_triggered),
                    render_cell("", col_diff, diff_alarm_triggered)
                ));

                emit(format!(
                    "└{}┴{}┴{}┘",
                    "─".repeat(col_temp_alarm),
                    "─".repeat(col_power),
                    "─".repeat(col_diff)
                ));
            } else {
                let col_alarm = term_width.saturating_sub(2);
                let alarm_inner = col_alarm.saturating_sub(4);
                let header_temp_alarm = label_value_line("Temperature Limit:", &temp_limit_value, alarm_inner);
                let header_diff = label_value_line_min_gap(diff_label, &diff_value, alarm_inner, 3);
                let temp_alarm_line_1 = label_value_line("Sensor:", max_temp_sensor, alarm_inner);
                let temp_alarm_line_2 = label_value_line("MAX Temperature:", &max_temp_value_str, alarm_inner);
                let power_line_1 = label_value_line("Threshold:", &power_threshold_value, alarm_inner);
                let power_line_2 = label_value_line("Current:", &power_current_value, alarm_inner);
                let diff_line_1 = label_value_line("Threshold:", &diff_threshold_value, alarm_inner);
                let diff_line_2 = label_value_line("Current:", &diff_current_value, alarm_inner);

                emit(format!(
                    "┌{}┐",
                    "─".repeat(col_alarm)
                ));
                emit(format!(
                    "│{}│",
                    render_cell("", col_alarm, false)
                ));
                emit(format!(
                    "│{}│",
                    render_cell("Alarms:", col_alarm, false)
                ));
                emit(format!(
                    "│{}│",
                    render_cell("", col_alarm, false)
                ));
                emit(format!(
                    "│{}│",
                    render_cell(&header_temp_alarm, col_alarm, temp_alarm_triggered)
                ));
                emit(format!(
                    "│{}│",
                    render_cell(&temp_alarm_line_1, col_alarm, temp_alarm_triggered)
                ));
                emit(format!(
                    "│{}│",
                    render_cell(&temp_alarm_line_2, col_alarm, temp_alarm_triggered)
                ));
                emit(format!(
                    "│{}│",
                    render_cell("", col_alarm, false)
                ));
                emit(format!(
                    "│{}│",
                    render_cell(header_power, col_alarm, power_alarm_triggered)
                ));
                emit(format!(
                    "│{}│",
                    render_cell(&power_line_1, col_alarm, power_alarm_triggered)
                ));
                emit(format!(
                    "│{}│",
                    render_cell(&power_line_2, col_alarm, power_alarm_triggered)
                ));
                emit(format!(
                    "│{}│",
                    render_cell("", col_alarm, false)
                ));
                emit(format!(
                    "│{}│",
                    render_cell(&header_diff, col_alarm, diff_alarm_triggered)
                ));
                emit(format!(
                    "│{}│",
                    render_cell(&diff_line_1, col_alarm, diff_alarm_triggered)
                ));
                emit(format!(
                    "│{}│",
                    render_cell(&diff_line_2, col_alarm, diff_alarm_triggered)
                ));
                emit(format!(
                    "│{}│",
                    render_cell("", col_alarm, false)
                ));
                emit(format!(
                    "└{}┘",
                    "─".repeat(col_alarm)
                ));
            }
        }

        emit(String::new());
        for line in render_bottom_controls(term_width, ui.status_text()) {
            emit(line);
        }

        let text = frame_output.clone().into_text().unwrap_or_else(|_| Text::from(frame_output));
        let _ = terminal.draw(|f| {
            let area = f.area();
            f.render_widget(Paragraph::new(text), area);
        });

        thread::sleep(Duration::from_secs_f64(config.interval));
    }
    Ok(())
    })();

    let _ = disable_raw_mode();
    let _ = execute!(terminal.backend_mut(), LeaveAlternateScreen);
    let _ = terminal.show_cursor();
    let _ = run_result;
}

// ============================================================================
// CLI Arguments
// ============================================================================

fn print_help() {
    println!("wireview - WireView Pro II GPU Monitor CLI");
    println!();
    println!("Usage: wireview [OPTIONS]");
    println!();
    println!("Options:");
    println!("  -n, --interval <SEC>   Set refresh interval in seconds (saves to config)");
    println!("  --help, -h             Show this help message");
    println!("  --version, -v          Show version");
    println!();
    println!("Examples:");
    println!("  wireview              Live mode with interval from config");
    println!("  wireview -n 1          Live mode with 1 second interval");
    println!();
    println!("Config file: ~/.config/wireview-monitor/config.conf");
}

fn print_version() {
    println!("wireview {}", VERSION);
}

fn parse_args() -> (Option<f64>, Option<String>) {
    let args: Vec<String> = std::env::args().collect();
    let mut interval: Option<f64> = None;
    let mut control_path: Option<String> = None;
    
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "-n" | "--interval" => {
                if i + 1 < args.len() {
                    interval = args[i + 1].parse().ok();
                    i += 1;
                }
            }
            "--control" => {
                if i + 1 < args.len() {
                    control_path = Some(args[i + 1].clone());
                    i += 1;
                }
            }
            "--help" | "-h" => {
                print_help();
                std::process::exit(0);
            }
            "--version" | "-v" => {
                print_version();
                std::process::exit(0);
            }
            _ => {
                eprintln!("Unknown option: {}", args[i]);
                eprintln!("Use --help for usage information.");
                std::process::exit(1);
            }
        }
        i += 1;
    }

    (interval, control_path)
}

// ============================================================================
// Main
// ============================================================================

fn main() {
    let (interval_arg, control_path) = parse_args();

    if let Some(control_path) = control_path {
        if let Err(err) = run_control_mode(&control_path) {
            eprintln!("Control error: {}", err);
            std::process::exit(1);
        }
        return;
    }

    let daemon_config = DaemonSettings::load();

    let mut config = CliConfig::load();

    if let Some(interval) = interval_arg {
        config.interval = interval;
        config.save();
    }

    live_mode(
        &mut config,
        &daemon_config.runtime_dir,
        daemon_config.decimal_places,
        daemon_config.update_interval,
    );
}
