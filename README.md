# wireview-pro-2-gpu

Linux userspace driver for WireView Pro II GPU power monitoring device.

> [!IMPORTANT]
> **DISCLAIMER**
>
> This is an unofficial, community-developed driver. It is not affiliated with, supported by, or officially connected to Thermal Grizzly.
>
> The device manufacturer (Thermal Grizzly) is not involved in this project in any way. Throughout this documentation, the term "device manufacturer" is used rather than the company name.

> [!CAUTION]
> **USE THIS SOFTWARE AT YOUR OWN RISK.**
>
> This software interacts directly with hardware via USB communication. While every effort has been made to ensure safe operation, the author cannot guarantee that this software will not cause damage to your device, computer, or any connected hardware.
>
> By using this software, you acknowledge and agree that:
> - You are solely responsible for any damage to your hardware, software, or data
> - You are solely responsible for any financial loss resulting from the use of this software
> - The author provides this software "AS IS" without any warranty of any kind
> - The author is not liable for any direct, indirect, incidental, special, or consequential damages
>
> If you do not agree with these terms, do not use this software.

## Description

This project provides a daemon that reads sensor data from the WireView Pro II GPU power monitor and exposes it to the system via files in `/run/wireview-pro-2-gpu/`. Any application can read these files to access real-time power, voltage, current, and temperature data.

## Features

- Real-time sensor data (updated every 500ms by default)
- 4 temperature sensors (T-In, T-Out, TS1, TS2)
- 6-pin power monitoring (voltage, current, power per pin)
- Total power, current, and voltage readings
- Automatic start/stop with device plug/unplug
- Configurable update interval and temperature units (°C/°F)
- No disk writes - all runtime data stored in RAM (`/run/`)

## Supported Hardware

- WireView Pro II GPU (USB VID: 0483, PID: 5740)

## Installation
```bash