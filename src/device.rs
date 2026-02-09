// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 Ivan Panayotov <panayotovip@duck.com>

use serialport::SerialPort;
use std::io::{Read, Write};
use std::time::Duration;
use crate::sensor::SensorData;

const VENDOR_ID: u16 = 0x0483;
const PRODUCT_ID: u16 = 0x5740;
const BAUD_RATE: u32 = 115200;
const CMD_READ_SENSORS: u8 = 0x04;
const RESPONSE_SIZE: usize = 100;

pub struct Device {
    port: Box<dyn SerialPort>,
}

impl Device {
    pub fn open(device_path: &str) -> Result<Self, String> {
        let path = if device_path == "auto" {
            Self::find_device()?
        } else {
            device_path.to_string()
        };

        let port = serialport::new(&path, BAUD_RATE)
            .timeout(Duration::from_millis(2000))
            .open()
            .map_err(|e| format!("Failed to open {}: {}", path, e))?;

        log::info!("Opened device at {}", path);
        Ok(Device { port })
    }

    fn find_device() -> Result<String, String> {
        let ports = serialport::available_ports()
            .map_err(|e| format!("Failed to enumerate ports: {}", e))?;

        for port in ports {
            if let serialport::SerialPortType::UsbPort(usb_info) = &port.port_type {
                if usb_info.vid == VENDOR_ID && usb_info.pid == PRODUCT_ID {
                    log::info!("Found device at {}", port.port_name);
                    return Ok(port.port_name);
                }
            }
        }

        Err("Device not found. Is WireView Pro II connected?".to_string())
    }

    pub fn read_sensors(&mut self) -> Result<SensorData, String> {
        // Clear input buffer
        self.port.clear(serialport::ClearBuffer::Input)
            .map_err(|e| format!("Failed to clear buffer: {}", e))?;

        // Send command
        self.port.write_all(&[CMD_READ_SENSORS])
            .map_err(|e| format!("Failed to send command: {}", e))?;

        // Small delay for device to respond
        std::thread::sleep(Duration::from_millis(100));

        // Read response
        let mut buffer = [0u8; RESPONSE_SIZE];
        self.port.read_exact(&mut buffer)
            .map_err(|e| format!("Failed to read response: {}", e))?;

        SensorData::parse(&buffer)
            .ok_or_else(|| "Failed to parse sensor data".to_string())
    }
}
