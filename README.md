# WIREVIEW Monitor

Linux userspace driver for WIREVIEW Pro II GPU power monitoring device.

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

This project provides a daemon that reads sensor data from the WIREVIEW Pro II GPU power monitor and exposes it to the system via files in `/run/wireview-monitor/`. Any application can read these files to access real-time power, voltage, current, and temperature data.

## Components

- **Daemon** - runs as a service, collects hardware sensor readings, writes them to RAM (`/run/wireview-monitor/`).
  Documentation: [daemon.md](docs/daemon.md)
- **CLI / UI client** - interacts with the daemon, provides monitoring and configuration interface.
  Documentation: [cli.md](docs/cli.md)

## Supported Hardware

- WIREVIEW Pro II GPU (USB VID: 0483, PID: 5740)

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

The project uses a Makefile to build and install binaries, systemd service, udev rules, and the default config file.

```bash
git clone https://github.com/panayotovip/wireview-monitor.git
cd wireview-monitor

# Build (release)
make release

# Install binaries + service + udev rules
sudo make install
```

## CLI Preview

![WIREVIEW CLI](docs/assets/cli.png)

## License

This project is licensed under the GNU General Public License v3.0 - see the [LICENSE](LICENSE) file for details.

## Author

Ivan Panayotov <panayotovip@duck.com>

## Support the Project

[![GitHub stars](https://img.shields.io/github/stars/panayotov/wireview-monitor?style=social)](https://github.com/panayotovip/wireview-monitor)

This project is developed and maintained in my free time. If you find it useful and it helped you in any way, consider supporting its continued development.

Ongoing development requires ongoing resources, including:
- Time for coding, testing, and debugging
- Hardware for testing and compatibility verification
- Documentation and community support

Your contribution helps keep this project alive and actively maintained.

**PayPal:** [paypal.me](https://paypal.me/panayotovip)

Any amount is greatly appreciated. Thank you for your support!

---

> **Note:** Donations are entirely voluntary and go directly to the developer. They help support continued work on this project in the developer's free time. Donations do not constitute a purchase, subscription, or contract, and do not entitle donors to request specific features, priority support, or any obligations from the developer.
