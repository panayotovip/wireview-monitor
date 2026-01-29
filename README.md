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

## Build Dependencies

Building from source requires Rust and system development packages.

### 1. Install Rust

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source ~/.cargo/env
```
For more information, see [rustup.rs](https://rustup.rs/).

### 2. Install system packages

**Debian/Ubuntu:**
```bash
sudo apt-get install build-essential pkg-config libudev-dev
```

**Fedora:**
```bash
sudo dnf install gcc pkg-config libudev-devel
```

**Arch Linux:**
```bash
sudo pacman -S base-devel pkgconf systemd-libs
```

## Installation

```bash
git clone 
cd wireview-pro-2-gpu
make
sudo make install
```

## Configuration

Configuration file: `/etc/wireview-pro-2-gpu.conf`
```ini
# Update interval in milliseconds
update_interval = 500

# Temperature unit: C or F
temperature_unit = C

# Decimal places for values
# Examples:
#   1 = "32.5 °C", "10.3 W"
#   2 = "32.54 °C", "10.32 W"
#   3 = "32.536 °C", "10.321 W"
decimal_places = 1

# Runtime directory path (RAM)
runtime_dir = /run/wireview-pro-2-gpu

# Device: auto or specific path (e.g., /dev/ttyACM0)
device = auto

# Log level for systemd journal: error, warn, info, debug
log_level = error

# User-defined log file (leave empty to disable)
user_log_file =

# Log level for user log file: error, warn, info, debug
user_log_file_level = debug
```

After changing configuration, restart the service:
```bash
sudo systemctl restart wireview-pro-2-gpu
```

## Usage

Once installed, sensor data is available in `/run/wireview-pro-2-gpu/`:
```bash
# Temperature sensors
cat /run/wireview-pro-2-gpu/temperature/in      # "32.5 °C"
cat /run/wireview-pro-2-gpu/temperature/out     # "28.3 °C"
cat /run/wireview-pro-2-gpu/temperature/ts1     # "26.9 °C"
cat /run/wireview-pro-2-gpu/temperature/ts2     # "34.2 °C"

# Pin 1
cat /run/wireview-pro-2-gpu/pin1/voltage        # "12.1 V"
cat /run/wireview-pro-2-gpu/pin1/current        # "0.9 A"
cat /run/wireview-pro-2-gpu/pin1/power          # "10.3 W"

# Pin 2
cat /run/wireview-pro-2-gpu/pin2/voltage        # "11.8 V"
cat /run/wireview-pro-2-gpu/pin2/current        # "0.8 A"
cat /run/wireview-pro-2-gpu/pin2/power          # "10.1 W"

# Pin 3
cat /run/wireview-pro-2-gpu/pin3/voltage        # "12.5 V"
cat /run/wireview-pro-2-gpu/pin3/current        # "0.9 A"
cat /run/wireview-pro-2-gpu/pin3/power          # "10.5 W"

# Pin 4
cat /run/wireview-pro-2-gpu/pin4/voltage        # "11.4 V"
cat /run/wireview-pro-2-gpu/pin4/current        # "0.8 A"
cat /run/wireview-pro-2-gpu/pin4/power          # "9.8 W"

# Pin 5
cat /run/wireview-pro-2-gpu/pin5/voltage        # "12.2 V"
cat /run/wireview-pro-2-gpu/pin5/current        # "0.9 A"
cat /run/wireview-pro-2-gpu/pin5/power          # "10.4 W"

# Pin 6
cat /run/wireview-pro-2-gpu/pin6/voltage        # "11.6 V"
cat /run/wireview-pro-2-gpu/pin6/current        # "0.9 A"
cat /run/wireview-pro-2-gpu/pin6/power          # "10.7 W"

# Totals
cat /run/wireview-pro-2-gpu/total/voltage       # "11.6 V"
cat /run/wireview-pro-2-gpu/total/current       # "5.2 A"
cat /run/wireview-pro-2-gpu/total/power         # "62.8 W"
```

### File structure

```
/run/wireview-pro-2-gpu/
├── temperature/
│   ├── in
│   ├── out
│   ├── ts1
│   └── ts2
├── pin1/
│   ├── voltage
│   ├── current
│   └── power
├── pin2/
│   ├── voltage
│   ├── current
│   └── power
├── pin3/
│   ├── voltage
│   ├── current
│   └── power
├── pin4/
│   ├── voltage
│   ├── current
│   └── power
├── pin5/
│   ├── voltage
│   ├── current
│   └── power
├── pin6/
│   ├── voltage
│   ├── current
│   └── power
└── total/
    ├── power
    ├── current
    └── voltage
```

### Available sensor files

| File | Description |
|------|-------------|
| `temperature/in` | Input temperature |
| `temperature/out` | Output temperature |
| `temperature/ts1` | Temperature sensor 1 |
| `temperature/ts2` | Temperature sensor 2 |
| `pin1/voltage` | Pin 1 voltage |
| `pin1/current` | Pin 1 current |
| `pin1/power` | Pin 1 power |
| `pin2/voltage` | Pin 2 voltage |
| `pin2/current` | Pin 2 current |
| `pin2/power` | Pin 2 power |
| `pin3/voltage` | Pin 3 voltage |
| `pin3/current` | Pin 3 current |
| `pin3/power` | Pin 3 power |
| `pin4/voltage` | Pin 4 voltage |
| `pin4/current` | Pin 4 current |
| `pin4/power` | Pin 4 power |
| `pin5/voltage` | Pin 5 voltage |
| `pin5/current` | Pin 5 current |
| `pin5/power` | Pin 5 power |
| `pin6/voltage` | Pin 6 voltage |
| `pin6/current` | Pin 6 current |
| `pin6/power` | Pin 6 power |
| `total/power` | Total power consumption |
| `total/current` | Total current |
| `total/voltage` | Input voltage |

## Service Management

```bash
# Check status
sudo systemctl status wireview-pro-2-gpu

# View logs
journalctl -u wireview-pro-2-gpu

# Restart service
sudo systemctl restart wireview-pro-2-gpu
```

## Uninstallation

```bash
cd wireview-pro-2-gpu
sudo make uninstall
```

This removes the binary, systemd service, and udev rules, but preserves the configuration file.

To completely remove all files including configuration:
```bash
sudo make uninstall
sudo rm /etc/wireview-pro-2-gpu.conf
```

## License

This project is licensed under the GNU General Public License v3.0 - see the [LICENSE](LICENSE) file for details.

## Author

Ivan Panayotov <panayotovip@duck.com>

## Support the Project

This project is developed and maintained in my free time. If you find it useful and it helped you in any way, consider supporting its continued development.

Ongoing development requires ongoing resources, including:
- Time for coding, testing, and debugging
- Hardware for testing and compatibility verification
- Documentation and community support

Your contribution helps keep this project alive and actively maintained.

**[Donation links here]**

**PayPal:** [paypal.me](https://paypal.me/panayotovip)

Any amount is greatly appreciated. Thank you for your support!

---

> **Note:** Donations are entirely voluntary and go directly to the developer. They help support continued work on this project in the developer's free time. Donations do not constitute a purchase, subscription, or contract, and do not entitle donors to request specific features, priority support, or any obligations from the developer.