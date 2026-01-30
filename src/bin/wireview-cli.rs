// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 Ivan Panayotov <panayotovip@duck.com>

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};

const RUNTIME_DIR: &str = "/run/wireview-pro-2-gpu";
const VERSION: &str = env!("CARGO_PKG_VERSION");

// ============================================================================
// Configuration - чете/пише ~/.config/wireview-cli.conf
// ============================================================================

#[derive(Debug, Serialize, Deserialize)]
struct CliConfig {
    #[serde(default = "default_interval")]
    interval: f64,
    
    #[serde(default = "default_history")]
    history: u64,
    
    #[serde(default = "default_alarm_power")]
    alarm_power: f64,
    
    #[serde(default = "default_alarm_current_diff")]
    alarm_current_diff: f64,
}

fn default_interval() -> f64 { 2.0 }
fn default_history() -> u64 { 120 }
fn default_alarm_power() -> f64 { 660.0 }
fn default_alarm_current_diff() -> f64 { 4.0 }

impl Default for CliConfig {
    fn default() -> Self {
        CliConfig {
            interval: default_interval(),
            history: default_history(),
            alarm_power: default_alarm_power(),
            alarm_current_diff: default_alarm_current_diff(),
        }
    }
}

impl CliConfig {
    fn config_path() -> PathBuf {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
        PathBuf::from(home).join(".config").join("wireview-cli.conf")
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
            "# wireview-cli configuration\n\n\
             # Refresh interval in seconds for live mode\n\
             interval = {}\n\n\
             # History duration in seconds (for graphs)\n\
             history = {}\n\n\
             # Power alarm threshold in Watts\n\
             alarm_power = {}\n\n\
             # Current difference alarm threshold in Amps\n\
             alarm_current_diff = {}\n",
            self.interval, self.history, self.alarm_power, self.alarm_current_diff
        );

        fs::write(&path, content).ok();
    }
}

// ============================================================================
// Data Reading - чете стойности от /run/wireview-pro-2-gpu/
// ============================================================================

fn read_value(path: &str) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

fn read_float(path: &str) -> Option<f64> {
    read_value(path).and_then(|s| {
        s.split_whitespace().next().and_then(|n| n.parse().ok())
    })
}

struct SensorData {
    temp_in: String,
    temp_out: String,
    temp_ts1: String,
    temp_ts2: String,
    pins: Vec<PinData>,
    total_power: String,
    total_current: String,
    total_voltage: String,
    total_power_val: f64,
    total_current_val: f64,
}

struct PinData {
    current: String,
    voltage: String,
    power: String,
    current_val: f64,
}

fn read_sensor_data() -> Option<SensorData> {
    if !Path::new(RUNTIME_DIR).exists() {
        return None;
    }

    let mut pins = Vec::new();
    for i in 1..=6 {
        pins.push(PinData {
            current: read_value(&format!("{}/pin{}/current", RUNTIME_DIR, i))?,
            voltage: read_value(&format!("{}/pin{}/voltage", RUNTIME_DIR, i))?,
            power: read_value(&format!("{}/pin{}/power", RUNTIME_DIR, i))?,
            current_val: read_float(&format!("{}/pin{}/current", RUNTIME_DIR, i)).unwrap_or(0.0),
        });
    }

    Some(SensorData {
        temp_in: read_value(&format!("{}/temperature/in", RUNTIME_DIR))?,
        temp_out: read_value(&format!("{}/temperature/out", RUNTIME_DIR))?,
        temp_ts1: read_value(&format!("{}/temperature/ts1", RUNTIME_DIR))?,
        temp_ts2: read_value(&format!("{}/temperature/ts2", RUNTIME_DIR))?,
        pins,
        total_power: read_value(&format!("{}/total/power", RUNTIME_DIR))?,
        total_current: read_value(&format!("{}/total/current", RUNTIME_DIR))?,
        total_voltage: read_value(&format!("{}/total/voltage", RUNTIME_DIR))?,
        total_power_val: read_float(&format!("{}/total/power", RUNTIME_DIR)).unwrap_or(0.0),
        total_current_val: read_float(&format!("{}/total/current", RUNTIME_DIR)).unwrap_or(0.0),
    })
}

// ============================================================================
// Display - еднократен режим (без аргументи)
// ============================================================================

fn print_once() {
    let data = match read_sensor_data() {
        Some(d) => d,
        None => {
            eprintln!("Error: Daemon not running. Directory {} not found.", RUNTIME_DIR);
            eprintln!("Start the daemon with: sudo systemctl start wireview-pro-2-gpu");
            std::process::exit(1);
        }
    };

    println!("WireView Pro II");
    println!("======================");
    println!();
    println!("Temperatures:");
    println!("  T-In:  {:>10}", data.temp_in);
    println!("  T-Out: {:>10}", data.temp_out);
    println!("  TS1:   {:>10}", data.temp_ts1);
    println!("  TS2:   {:>10}", data.temp_ts2);
    println!();
    println!("Per-Pin Data:");
    for (i, pin) in data.pins.iter().enumerate() {
        println!("  Pin {}: {:>8}, {:>8}, {:>8}", i + 1, pin.current, pin.voltage, pin.power);
    }
    println!();
    println!("Totals:");
    println!("  Power:   {:>10}", data.total_power);
    println!("  Current: {:>10}", data.total_current);
    println!("  Voltage: {:>10}", data.total_voltage);
}

// ============================================================================
// Display - live режим с графики и аларми
// ============================================================================

fn clear_screen() {
    print!("\x1B[2J\x1B[1;1H");
    io::stdout().flush().ok();
}

fn get_terminal_width() -> usize {
    term_size::dimensions().map(|(w, _)| w).unwrap_or(80)
}

/// Рисува хоризонтален бар за тока (0-10A скала)
fn draw_current_bar(current: f64, max: f64, width: usize) -> String {
    let filled = ((current / max) * width as f64).min(width as f64) as usize;
    let empty = width.saturating_sub(filled);
    format!("{}{}", "█".repeat(filled), "·".repeat(empty))
}

/// Рисува sparkline графика от history данни
fn draw_history(history: &[f64], width: usize) -> String {
    if history.is_empty() {
        return " ".repeat(width);
    }

    let blocks = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    let max_val = history.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let min_val = history.iter().cloned().fold(f64::INFINITY, f64::min);
    let range = if (max_val - min_val).abs() < 0.001 { 1.0 } else { max_val - min_val };

    let mut result = String::new();
    
    // Вземаме последните `width` точки
    let start = history.len().saturating_sub(width);
    for val in &history[start..] {
        let normalized = ((val - min_val) / range * 7.0) as usize;
        result.push(blocks[normalized.min(7)]);
    }

    // Padding отляво ако няма достатъчно данни
    while result.chars().count() < width {
        result.insert(0, ' ');
    }

    result
}

fn live_mode(config: &CliConfig) {
    // История за графиките: 6 пина + 1 total
    let mut history: Vec<Vec<f64>> = vec![Vec::new(); 7];
    let max_history_points = (config.history as f64 / config.interval) as usize;
    
    loop {
        clear_screen();
        
        let data = match read_sensor_data() {
            Some(d) => d,
            None => {
                eprintln!("Error: Daemon not running. Waiting...");
                thread::sleep(Duration::from_secs(1));
                continue;
            }
        };

        // Обновяване на историята (за графиките)
        for (i, pin) in data.pins.iter().enumerate() {
            history[i].push(pin.current_val);
            if history[i].len() > max_history_points {
                history[i].remove(0);
            }
        }
        history[6].push(data.total_current_val);
        if history[6].len() > max_history_points {
            history[6].remove(0);
        }

        // Изчисляване на current difference (за алармата)
        let currents: Vec<f64> = data.pins.iter().map(|p| p.current_val).collect();
        let min_current = currents.iter().cloned().fold(f64::INFINITY, f64::min);
        let max_current = currents.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        let current_diff = max_current - min_current;
        let min_pin = currents.iter().position(|&c| (c - min_current).abs() < 0.001).unwrap_or(0) + 1;
        let max_pin = currents.iter().position(|&c| (c - max_current).abs() < 0.001).unwrap_or(0) + 1;

        // Размери
        let width = get_terminal_width().max(81);
        let inner_width = width - 2;
        let half_width = (width - 3) / 2;
        let bar_width = 18;
        let history_width = (width - 62).max(10);

        // === HEADER ===
        println!("┌{}┐", "─".repeat(inner_width));
        println!("│ WireView Pro II GPU {:>w$}│", "", w = inner_width - 21);
        println!("│ Refresh: {}s    History: {}s {:>w$}│", 
                 config.interval, config.history, "", 
                 w = inner_width - 26 - format!("{}", config.interval).len() - format!("{}", config.history).len());
        
        // === TEMPERATURES ===
        println!("├{}┤", "─".repeat(inner_width));
        let temp_line = format!(" Temperatures:  T-In: {}  T-Out: {}  TS1: {}  TS2: {}", 
                                data.temp_in, data.temp_out, data.temp_ts1, data.temp_ts2);
        println!("│{:<w$}│", temp_line, w = inner_width);

        // === PIN TABLE HEADER ===
        println!("├{}┤", "─".repeat(inner_width));
        println!("│ PIN │ Power   │ Voltage  │ Current (0-10A)      │ History {:>w$}│", "", w = history_width - 8);
        println!("├─────┼─────────┼──────────┼──────────────────────┼{}┤", "─".repeat(history_width + 1));

        // === PIN DATA ===
        for (i, pin) in data.pins.iter().enumerate() {
            let bar = draw_current_bar(pin.current_val, 10.0, bar_width);
            let hist = draw_history(&history[i], history_width);
            println!("│  {}  │ {:>7} │ {:>8} │ {} {:>5} │ {}│",
                     i + 1, pin.power, pin.voltage, bar, pin.current, hist);
        }

        // === TOTAL ===
        println!("├─────┼─────────┼──────────┼──────────────────────┼{}┤", "─".repeat(history_width + 1));
        let total_bar = draw_current_bar(data.total_current_val, 10.0, bar_width);
        let total_hist = draw_history(&history[6], history_width);
        println!("│ TOT │ {:>7} │ {:>8} │ {} {:>5} │ {}│",
                 data.total_power, data.total_voltage, total_bar, data.total_current, total_hist);

        // === ALARMS ===
        println!("├{}┬{}┤", "─".repeat(half_width), "─".repeat(width - half_width - 3));
        
        let power_ok = data.total_power_val <= config.alarm_power;
        let diff_ok = current_diff <= config.alarm_current_diff;
        let power_status = if power_ok { "[OK]" } else { "[⚠ ALARM]" };
        let diff_status = if diff_ok { "[OK]" } else { "[⚠ ALARM]" };

        // Ред 1: Заглавия
        let left1 = format!(" ⚡ Power Limit");
        let right1 = format!(" ⚖  Current Difference");
        println!("│{:<w1$}│{:<w2$}│", left1, right1, w1 = half_width, w2 = width - half_width - 3);

        // Ред 2: Thresholds
        let left2 = format!(" Threshold: {:.1} W", config.alarm_power);
        let right2 = format!(" Threshold: {:.2} A", config.alarm_current_diff);
        println!("│{:<w1$}│{:<w2$}│", left2, right2, w1 = half_width, w2 = width - half_width - 3);

        // Ред 3: Current values + status
        let left3 = format!(" Current: {:>7.1} W {}", data.total_power_val, power_status);
        let right3 = format!(" Current: {:>5.2} A (Pin{}↔Pin{}) {}", current_diff, min_pin, max_pin, diff_status);
        println!("│{:<w1$}│{:<w2$}│", left3, right3, w1 = half_width, w2 = width - half_width - 3);

        println!("└{}┴{}┘", "─".repeat(half_width), "─".repeat(width - half_width - 3));

        thread::sleep(Duration::from_secs_f64(config.interval));
    }
}

// ============================================================================
// CLI Arguments
// ============================================================================

fn print_help() {
    println!("wireview-cli - WireView Pro II GPU Monitor CLI");
    println!();
    println!("Usage: wireview-cli [OPTIONS]");
    println!();
    println!("Options:");
    println!("  --live, -l             Live monitoring mode");
    println!("  -n, --interval <SEC>   Set refresh interval in seconds (saves to config)");
    println!("  --help, -h             Show this help message");
    println!("  --version, -v          Show version");
    println!();
    println!("Examples:");
    println!("  wireview-cli              Show current values once");
    println!("  wireview-cli --live       Live mode with interval from config");
    println!("  wireview-cli --live -n 1  Live mode with 1 second interval");
    println!();
    println!("Config file: ~/.config/wireview-cli.conf");
}

fn print_version() {
    println!("wireview-cli {}", VERSION);
}

fn parse_args() -> (bool, Option<f64>) {
    let args: Vec<String> = std::env::args().collect();
    let mut live = false;
    let mut interval: Option<f64> = None;
    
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

    (live, interval)
}

// ============================================================================
// Main
// ============================================================================

fn main() {
    let (is_live, interval_arg) = parse_args();

    if is_live {
        let mut config = CliConfig::load();
        
        // Ако е подаден -n, обновява конфига
        if let Some(interval) = interval_arg {
            config.interval = interval;
            config.save();
        }
        
        live_mode(&config);
    } else {
        print_once();
    }
}
