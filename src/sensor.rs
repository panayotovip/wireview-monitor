// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 Ivan Panayotov <panayotovip@duck.com>

#[derive(Debug, Default, Clone, Copy)]
pub struct Temperature {
    pub t_in: f64,
    pub t_out: f64,
    pub ts1: f64,
    pub ts2: f64,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct PinData {
    pub voltage: f64,
    pub current: f64,
    pub power: f64,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct TotalData {
    pub voltage: f64,
    pub current: f64,
    pub power: f64,
}

#[derive(Debug, Default, Clone)]
pub struct SensorData {
    pub temperature: Temperature,
    pub pins: [PinData; 6],
    pub total: TotalData,
}

impl SensorData {
    pub fn parse(data: &[u8]) -> Option<Self> {
        if data.len() < 100 {
            return None;
        }

        // Temperatures: 4x uint16 (bytes 0-7), in 0.1°C
        let t_in = u16::from_le_bytes([data[0], data[1]]) as f64 / 10.0;
        let t_out = u16::from_le_bytes([data[2], data[3]]) as f64 / 10.0;
        let ts1 = u16::from_le_bytes([data[4], data[5]]) as f64 / 10.0;
        let ts2 = u16::from_le_bytes([data[6], data[7]]) as f64 / 10.0;

        let temperature = Temperature { t_in, t_out, ts1, ts2 };

        // Per-pin data: 6 pins × (voltage, current, power) as uint32 (bytes 8+)
        // First uint32 at offset 8 seems to be unused/unknown, pin data starts at offset 12
        let mut pins = [PinData::default(); 6];
        
        for i in 0..6 {
            let base = 12 + i * 12; // 3 uint32s per pin = 12 bytes
            
            let voltage_mv = u32::from_le_bytes([
                data[base], data[base + 1], data[base + 2], data[base + 3]
            ]);
            let current_ma = u32::from_le_bytes([
                data[base + 4], data[base + 5], data[base + 6], data[base + 7]
            ]);
            let power_mw = u32::from_le_bytes([
                data[base + 8], data[base + 9], data[base + 10], data[base + 11]
            ]);

            pins[i] = PinData {
                voltage: voltage_mv as f64 / 1000.0,
                current: current_ma as f64 / 1000.0,
                power: power_mw as f64 / 1000.0,
            };
        }

        // Totals at end (offsets 84, 88, 92)
        let total_power = u32::from_le_bytes([data[84], data[85], data[86], data[87]]) as f64 / 1000.0;
        let total_current = u32::from_le_bytes([data[88], data[89], data[90], data[91]]) as f64 / 1000.0;
        let total_voltage = u32::from_le_bytes([data[92], data[93], data[94], data[95]]) as f64 / 1000.0;

        let total = TotalData {
            voltage: total_voltage,
            current: total_current,
            power: total_power,
        };

        Some(SensorData { temperature, pins, total })
    }
}
