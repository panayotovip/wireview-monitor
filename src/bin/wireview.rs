// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 Ivan Panayotov <panayotovip@duck.com>

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};

const DAEMON_CONFIG_PATH: &str = "/etc/wireview-monitor.conf";
const DEFAULT_RUNTIME_DIR: &str = "/run/wireview-monitor";
const DEFAULT_DECIMAL_PLACES: u8 = 1;
const VERSION: &str = "0.1.2";
const HISTORY_SECONDS: u64 = 120;
const DEFAULT_DUMP_FRAMES: usize = 5;

// ============================================================================
// Configuration - reads/writes ~/.config/wireview-monitor/config.conf
// ============================================================================

#[derive(Debug, Serialize, Deserialize)]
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
}

#[derive(Debug, Deserialize)]
struct DaemonConfig {
    #[serde(default = "default_decimal_places")]
    decimal_places: u8,

    #[serde(default = "default_runtime_dir")]
    runtime_dir: String,
}

fn default_interval() -> f64 { 2.0 }
fn default_per_pin_current_max() -> f64 { 10.0 }
fn default_alarm_power() -> f64 { 660.0 }
fn default_alarm_current_diff() -> f64 { 4.0 }
fn default_alarm_temperature() -> f64 { 60.0 }
fn default_decimal_places() -> u8 { DEFAULT_DECIMAL_PLACES }
fn default_runtime_dir() -> String { DEFAULT_RUNTIME_DIR.to_string() }

impl Default for CliConfig {
    fn default() -> Self {
        CliConfig {
            interval: default_interval(),
            per_pin_current_max: default_per_pin_current_max(),
            alarm_power: default_alarm_power(),
            alarm_current_diff: default_alarm_current_diff(),
            alarm_temperature: default_alarm_temperature(),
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
             alarm_temperature = {}\n",
            self.interval, self.per_pin_current_max,
            self.alarm_power, self.alarm_current_diff, self.alarm_temperature
        );

        fs::write(&path, content).ok();
    }
}

impl DaemonConfig {
    fn load() -> Self {
        match fs::read_to_string(DAEMON_CONFIG_PATH) {
            Ok(contents) => toml::from_str(&contents).unwrap_or_else(|_| Self::default()),
            Err(_) => Self::default(),
        }
    }
}

impl Default for DaemonConfig {
    fn default() -> Self {
        DaemonConfig {
            decimal_places: default_decimal_places(),
            runtime_dir: default_runtime_dir(),
        }
    }
}

// ============================================================================
// Data Reading - reads values from /run/wireview-monitor/
// ============================================================================

fn read_value(path: &str) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

fn read_float(path: &str) -> Option<f64> {
    read_value(path).and_then(|s| {
        s.split_whitespace().next().and_then(|n| n.parse().ok())
    })
}

fn format_number(value: f64, decimal_places: u8) -> String {
    format!("{:.prec$}", value, prec = decimal_places as usize)
}

fn format_value(value: f64, unit: &str, decimal_places: u8) -> String {
    format!("{} {}", format_number(value, decimal_places), unit)
}

fn celsius_to_fahrenheit(value: f64) -> f64 {
    (value * 9.0 / 5.0) + 32.0
}

fn pad_left(value: &str, width: usize) -> String {
    format!("{:>width$}", value, width = width)
}

fn pad_right(value: &str, width: usize) -> String {
    format!("{:<width$}", value, width = width)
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

struct PinData {
    current: f64,
    voltage: f64,
    power: f64,
}

fn read_sensor_data(runtime_dir: &str) -> Option<SensorData> {
    if !Path::new(runtime_dir).exists() {
        return None;
    }

    // Extract temperature unit from first temp reading
    let temp_in_str = read_value(&format!("{}/temperature/in", runtime_dir))?;
    let temp_unit = if temp_in_str.contains("°F") { "°F" } else { "°C" }.to_string();

    let mut pins = Vec::new();
    for i in 1..=6 {
        pins.push(PinData {
            current: read_float(&format!("{}/pin{}/current", runtime_dir, i))?,
            voltage: read_float(&format!("{}/pin{}/voltage", runtime_dir, i))?,
            power: read_float(&format!("{}/pin{}/power", runtime_dir, i))?,
        });
    }

    Some(SensorData {
        temp_in: read_float(&format!("{}/temperature/in", runtime_dir))?,
        temp_out: read_float(&format!("{}/temperature/out", runtime_dir))?,
        temp_ts1: read_float(&format!("{}/temperature/ts1", runtime_dir))?,
        temp_ts2: read_float(&format!("{}/temperature/ts2", runtime_dir))?,
        temp_unit,
        pins,
        total_power: read_float(&format!("{}/total/power", runtime_dir))?,
        total_current: read_float(&format!("{}/total/current", runtime_dir))?,
        total_voltage: read_float(&format!("{}/total/voltage", runtime_dir))?,
    })
}

// ============================================================================
// Display - one-time mode (no arguments)
// ============================================================================

fn print_once(runtime_dir: &str, decimal_places: u8) {
    let data = match read_sensor_data(runtime_dir) {
        Some(d) => d,
        None => {
            eprintln!("Error: Daemon not running. Directory {} not found.", runtime_dir);
            eprintln!("Start the daemon with: sudo systemctl start wireview-daemon");
            std::process::exit(1);
        }
    };

    println!("WireView Pro II");
    println!("======================");
    println!();
    println!("Temperatures:");
    println!("  T-In:  {:>6.prec$} {}", data.temp_in, data.temp_unit, prec = decimal_places as usize);
    println!("  T-Out: {:>6.prec$} {}", data.temp_out, data.temp_unit, prec = decimal_places as usize);
    println!("  TS1:   {:>6.prec$} {}", data.temp_ts1, data.temp_unit, prec = decimal_places as usize);
    println!("  TS2:   {:>6.prec$} {}", data.temp_ts2, data.temp_unit, prec = decimal_places as usize);
    println!();
    println!("Per-Pin Data:");
    for (i, pin) in data.pins.iter().enumerate() {
        println!(
            "  Pin {}: {:>5.prec$} A, {:>6.prec$} V, {:>6.prec$} W",
            i + 1,
            pin.current,
            pin.voltage,
            pin.power,
            prec = decimal_places as usize
        );
    }
    println!();
    println!("Totals:");
    println!("  Power:   {:>6.prec$} W", data.total_power, prec = decimal_places as usize);
    println!("  Current: {:>6.prec$} A", data.total_current, prec = decimal_places as usize);
    println!("  Voltage: {:>6.prec$} V", data.total_voltage, prec = decimal_places as usize);
}

// ============================================================================
// Display - live mode with graphs and alarms
// ============================================================================

fn clear_screen() {
    print!("\x1B[H\x1B[2J\x1B[3J");
    io::stdout().flush().ok();
}

fn get_terminal_width() -> usize {
    term_size::dimensions().map(|(w, _)| w).unwrap_or(120)
}

/// Draw current bars (with dots and without dots)
fn draw_current_bars(current: f64, max_amps: f64, width: usize) -> (String, String) {
    let ratio = (current / max_amps).min(1.0);
    let filled = ((ratio * width as f64) as usize).max(if current > 0.0 { 1 } else { 0 });
    let empty = width.saturating_sub(filled);
    let with_dots = format!("{}{}", "█".repeat(filled), "·".repeat(empty));
    let no_dots = format!("{}{}", "█".repeat(filled), " ".repeat(empty));
    (with_dots, no_dots)
}

/// Draw 3-row braille graph for history
/// Returns (top_row, mid_row, bot_row)
fn draw_history_3rows(history: &[f64], width: usize, max_val: f64) -> (String, String, String) {
    let mut top = String::new();
    let mut mid = String::new();
    let mut bot = String::new();
    
    if history.is_empty() {
        return (" ".repeat(width), " ".repeat(width), " ".repeat(width));
    }
    
    // Take last `width` points
    let start = history.len().saturating_sub(width);
    let data = &history[start..];
    
    // Left padding if not enough data
    let padding = width.saturating_sub(data.len());
    top.push_str(&" ".repeat(padding));
    mid.push_str(&" ".repeat(padding));
    bot.push_str(&" ".repeat(padding));
    
    for &val in data {
        // Normalize to 0-1 based on max_val
        let ratio = (val / max_val).min(1.0);
        // Convert to 0-8 levels (for 3 rows)
        let level = (ratio * 8.0) as u8;
        
        // Braille chars for different levels
        // Bottom row: levels 1-3
        // Middle row: levels 4-6  
        // Top row: levels 7-8
        
        let (t, m, b) = match level {
            0 => (' ', ' ', ' '),
            1 => (' ', ' ', '⣀'),
            2 => (' ', ' ', '⣤'),
            3 => (' ', ' ', '⣶'),
            4 => (' ', '⣀', '⣿'),
            5 => (' ', '⣤', '⣿'),
            6 => (' ', '⣶', '⣿'),
            7 => ('⣀', '⣿', '⣿'),
            _ => ('⣿', '⣿', '⣿'),
        };
        
        top.push(t);
        mid.push(m);
        bot.push(b);
    }
    
    (top, mid, bot)
}

fn live_mode(
    config: &CliConfig,
    runtime_dir: &str,
    decimal_places: u8,
    dump_path: Option<String>,
    dump_frames: usize,
) {
    // History for graphs: 6 pins + 1 total
    let mut history: Vec<Vec<f64>> = vec![Vec::new(); 7];
    let max_history_points = (HISTORY_SECONDS as f64 / config.interval) as usize;
    
    // Total max is 6x per-pin max
    let total_current_max = config.per_pin_current_max * 6.0;
    let mut dump_remaining = dump_frames;
    let mut dump_output = String::new();
    
    loop {
        clear_screen();
        let mut frame_output = String::new();
        let mut emit = |line: String| {
            println!("{}", line);
            if dump_path.is_some() {
                frame_output.push_str(&line);
                frame_output.push('\n');
            }
        };
        
        let data = match read_sensor_data(runtime_dir) {
            Some(d) => d,
            None => {
                eprintln!("Error: Daemon not running. Waiting...");
                thread::sleep(Duration::from_secs(1));
                continue;
            }
        };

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

        let term_width = get_terminal_width();
        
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
            let current_value = format_value(pin.current, "A", decimal_places);
            let current_mid = render_current_cell(
                &bar,
                Some(&current_value),
                current_col_width,
                bar_width,
            );
            let current_empty = render_current_cell(&bar_fill, None, current_col_width, bar_width);
            let (hist_top, hist_mid, hist_bot) = draw_history_3rows(&history[i], history_width, config.per_pin_current_max);
            
            let pin_cell = format!("{:^width$}", i + 1, width = col_pin);
            let power_cell = pad_cell_right(&format_value(pin.power, "W", decimal_places), col_power);
            let voltage_cell = pad_cell_right(&format_value(pin.voltage, "V", decimal_places), col_voltage);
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
            // Row 3 (bottom)
            emit(format!(
                "│{}│{}│{}│{}│{}",
                empty_pin,
                empty_power,
                empty_voltage,
                current_empty,
                hist_bot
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
        let total_current_value = format_value(data.total_current, "A", decimal_places);
        let total_current_mid = render_current_cell(
            &total_bar,
            Some(&total_current_value),
            current_col_width,
            bar_width,
        );
        let total_current_empty = render_current_cell(&total_bar_fill, None, current_col_width, bar_width);
        let (tot_top, tot_mid, tot_bot) = draw_history_3rows(&history[6], history_width, total_current_max);
        
        let total_pin_cell = format!("{:^width$}", "TOT", width = col_pin);
            let total_power_cell = pad_cell_right(&format_value(data.total_power, "W", decimal_places), col_power);
            let total_voltage_cell = pad_cell_right(&format_value(data.total_voltage, "V", decimal_places), col_voltage);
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
        emit(format!(
            "│{}│{}│{}│{}│{}",
            empty_pin,
            empty_power,
            empty_voltage,
            total_current_empty,
            tot_bot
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

        let col_temp = 39;
        let col_temp_alarm = 33;
        let col_power = 26;
        let col_diff = 33;

        let invert = |text: String, active: bool| -> String {
            if active {
                format!("\x1b[7m{}\x1b[0m", text)
            } else {
                text
            }
        };

        let make_cell = |content: &str, width: usize, active: bool| -> String {
            invert(pad_right(content, width), active)
        };

        emit(format!(
            "┌{}┬{}┬{}┬{}┐",
            "─".repeat(col_temp),
            "─".repeat(col_temp_alarm),
            "─".repeat(col_power),
            "─".repeat(col_diff)
        ));

        emit(format!(
            "│{}│{}│{}│{}│",
            make_cell("", col_temp, false),
            make_cell("", col_temp_alarm, temp_alarm_triggered),
            make_cell("", col_power, power_alarm_triggered),
            make_cell("", col_diff, diff_alarm_triggered)
        ));

        let header_temp = " Temperatures:";
        let header_temp_alarm = format!(
            " Temperature Limit: {}",
            pad_left(&format_value(temp_alarm_value, &data.temp_unit, decimal_places), 10)
        );
        let header_power = " Power Limit";
        let header_diff = format!(" MAX Difference   (Pin{} ↔ Pin{})", min_pin, max_pin);
        emit(format!(
            "│{}│{}│{}│{}│",
            make_cell(header_temp, col_temp, false),
            make_cell(&header_temp_alarm, col_temp_alarm, temp_alarm_triggered),
            make_cell(header_power, col_power, power_alarm_triggered),
            make_cell(&header_diff, col_diff, diff_alarm_triggered)
        ));

        emit(format!(
            "│{}│{}│{}│{}│",
            make_cell("", col_temp, false),
            make_cell("", col_temp_alarm, temp_alarm_triggered),
            make_cell("", col_power, power_alarm_triggered),
            make_cell("", col_diff, diff_alarm_triggered)
        ));

        let temp_line_1 = format!(
            " T-In: {}    TS1: {}",
            pad_left(&format_value(data.temp_in, &data.temp_unit, decimal_places), 9),
            pad_left(&format_value(data.temp_ts1, &data.temp_unit, decimal_places), 9)
        );
        let temp_alarm_line_1 = format!(
            " Sensor: {}",
            pad_left(max_temp_sensor, 20)
        );
        let power_line_1 = format!(
            " Threshold: {}",
            pad_left(&format_value(config.alarm_power, "W", decimal_places), 10)
        );
        let diff_line_1 = format!(
            " Threshold: {}",
            pad_left(&format_value(config.alarm_current_diff, "A", decimal_places), 10)
        );
        emit(format!(
            "│{}│{}│{}│{}│",
            make_cell(&temp_line_1, col_temp, false),
            make_cell(&temp_alarm_line_1, col_temp_alarm, temp_alarm_triggered),
            make_cell(&power_line_1, col_power, power_alarm_triggered),
            make_cell(&diff_line_1, col_diff, diff_alarm_triggered)
        ));

        emit(format!(
            "│{}│{}│{}│{}│",
            make_cell("", col_temp, false),
            make_cell("", col_temp_alarm, temp_alarm_triggered),
            make_cell("", col_power, power_alarm_triggered),
            make_cell("", col_diff, diff_alarm_triggered)
        ));

        let temp_line_2 = format!(
            " T-Out: {}    TS2: {}",
            pad_left(&format_value(data.temp_out, &data.temp_unit, decimal_places), 9),
            pad_left(&format_value(data.temp_ts2, &data.temp_unit, decimal_places), 9)
        );
        let temp_alarm_line_2 = format!(
            " MAX Temperature: {}",
            pad_left(&format_value(max_temp_value, &data.temp_unit, decimal_places), 9)
        );
        let power_line_2 = format!(
            " Current: {}",
            pad_left(&format_value(data.total_power, "W", decimal_places), 10)
        );
        let diff_line_2 = format!(
            " Current: {}",
            pad_left(&format_value(current_diff, "A", decimal_places), 10)
        );
        emit(format!(
            "│{}│{}│{}│{}│",
            make_cell(&temp_line_2, col_temp, false),
            make_cell(&temp_alarm_line_2, col_temp_alarm, temp_alarm_triggered),
            make_cell(&power_line_2, col_power, power_alarm_triggered),
            make_cell(&diff_line_2, col_diff, diff_alarm_triggered)
        ));

        emit(format!(
            "│{}│{}│{}│{}│",
            make_cell("", col_temp, false),
            make_cell("", col_temp_alarm, temp_alarm_triggered),
            make_cell("", col_power, power_alarm_triggered),
            make_cell("", col_diff, diff_alarm_triggered)
        ));

        emit(format!(
            "└{}┴{}┴{}┴{}┘",
            "─".repeat(col_temp),
            "─".repeat(col_temp_alarm),
            "─".repeat(col_power),
            "─".repeat(col_diff)
        ));

        if let Some(ref path) = dump_path {
            dump_output.push_str(&frame_output);
            dump_output.push('\n');
            if dump_remaining > 0 {
                dump_remaining -= 1;
            }
            if dump_remaining == 0 {
                if let Err(e) = fs::write(path, dump_output.as_bytes()) {
                    eprintln!("Failed to write dump file {}: {}", path, e);
                }
                break;
            }
        }

        thread::sleep(Duration::from_secs_f64(config.interval));
    }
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
    println!("  --live, -l             Live monitoring mode");
    println!("  -n, --interval <SEC>   Set refresh interval in seconds (saves to config)");
    println!("  --dump <FILE>          Save 5 live frames to a file");
    println!("  --dump-frames <N>      Number of frames to dump (default: 5)");
    println!("  --help, -h             Show this help message");
    println!("  --version, -v          Show version");
    println!();
    println!("Examples:");
    println!("  wireview              Show current values once");
    println!("  wireview --live       Live mode with interval from config");
    println!("  wireview --live -n 1  Live mode with 1 second interval");
    println!();
    println!("Config file: ~/.config/wireview-monitor/config.conf");
}

fn print_version() {
    println!("wireview {}", VERSION);
}

fn parse_args() -> (bool, Option<f64>, Option<String>, usize) {
    let args: Vec<String> = std::env::args().collect();
    let mut live = false;
    let mut interval: Option<f64> = None;
    let mut dump_path: Option<String> = None;
    let mut dump_frames: usize = DEFAULT_DUMP_FRAMES;
    
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--live" | "-l" => live = true,
            "-n" | "--interval" => {
                if i + 1 < args.len() {
                    interval = args[i + 1].parse().ok();
                    i += 1;
                }
            }
            "--dump" => {
                if i + 1 < args.len() {
                    dump_path = Some(args[i + 1].clone());
                    i += 1;
                }
            }
            "--dump-frames" => {
                if i + 1 < args.len() {
                    dump_frames = args[i + 1].parse().unwrap_or(DEFAULT_DUMP_FRAMES);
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

    (live, interval, dump_path, dump_frames)
}

// ============================================================================
// Main
// ============================================================================

fn main() {
    let (is_live, interval_arg, dump_path, dump_frames) = parse_args();
    let daemon_config = DaemonConfig::load();

    if is_live {
        let mut config = CliConfig::load();
        
        if let Some(interval) = interval_arg {
            config.interval = interval;
            config.save();
        }
        
        live_mode(
            &config,
            &daemon_config.runtime_dir,
            daemon_config.decimal_places,
            dump_path,
            dump_frames,
        );
    } else {
        print_once(&daemon_config.runtime_dir, daemon_config.decimal_places);
    }
}
