# WIREVIEW CLI

[Back to project README](../README.md)
[Daemon documentation](daemon.md)

The WIREVIEW CLI is a terminal UI for live monitoring and settings management. It reads sensor snapshots produced by the daemon and can apply both CLI and daemon settings.

## Availability

The CLI binary is installed by `make install` as `wireview` in `/usr/local/bin` (unless `PREFIX` is overridden).

## Run

```bash
wireview
```

The CLI expects the daemon to be running and writing data to `/run/wireview-monitor/`.

## Command-line options

```text
-n, --interval <SEC>   Set refresh interval in seconds (saves to CLI config)
--help, -h             Show help
--version, -v          Show version
```

## Views and controls

### Live view

- `S` - open Settings
- `H` - open Help
- `Q` or `ESC` - quit (confirmation)

### Settings view

- `J`/`K` or arrow keys - move selection
- `Left`/`Right` - change value, or switch tabs when on the tab row
- `ENTER` or `A` - apply changes
- `B` or `ESC` - back
- `H` - help
- `Q` - quit (confirmation)

### Help view

- `ESC` or `B` - back
- `S` - settings
- `Q` - quit (confirmation)

### Confirm dialogs

- Exit confirm: `Y`/`N`, `Left`/`Right`/`Tab` to switch, `ENTER` to select
- Unsaved changes: `Left`/`Right`/`Tab` to switch, `ENTER` to apply/discard

### Sudo prompt (daemon settings)

When applying daemon settings as a non-root user, the CLI shows a password prompt. Enter your sudo password and press `ENTER` to continue, or `ESC` to cancel.

## CLI configuration

The CLI stores its configuration in:

```
~/.config/wireview-monitor/config.conf
```

Fields:
- `interval` - live refresh interval (seconds)
- `per_pin_current_max` - current scale per pin (A)
- `alarm_power` - power alarm threshold (W)
- `alarm_current_diff` - current delta alarm threshold (A)
- `alarm_temperature` - temperature alarm threshold (C/F)
- `alarm_beep_interval` - alarm bell interval (seconds)

Daemon configuration is stored separately in `/etc/wireview-monitor/config.conf` and is documented in [daemon.md](daemon.md).

## Screenshots

![WIREVIEW CLI Live](assets/cli-live.png)
![WIREVIEW CLI Settings](assets/cli-settings.png)

## Troubleshooting

- **No data / empty UI**: ensure the daemon is running and `/run/wireview-monitor/` exists.
- **Permission error when applying daemon settings**: re-run the CLI as a user with sudo access.
- **UI input not responding**: verify your terminal supports raw mode (most standard terminals do).
