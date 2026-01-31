# wireview-monitor Makefile

PREFIX ?= /usr/local
BINDIR = $(PREFIX)/bin
CONFDIR = /etc
SYSTEMDDIR = /etc/systemd/system
UDEVDIR = /etc/udev/rules.d

.PHONY: all build release install uninstall clean

all: build

build:
	cargo build

release:
	cargo build --release

install: release
	@echo "Installing wireview-monitor..."
	install -Dm755 target/release/wireview-daemon $(DESTDIR)$(BINDIR)/wireview-daemon
	install -Dm755 target/release/wireview $(DESTDIR)$(BINDIR)/wireview
	@if [ ! -f $(DESTDIR)$(CONFDIR)/wireview-monitor.conf ]; then \
		install -Dm644 wireview-monitor.conf $(DESTDIR)$(CONFDIR)/wireview-monitor.conf; \
		echo "Installed config file"; \
	else \
		echo "Config file already exists, skipping"; \
	fi
	install -Dm644 wireview-daemon.service $(DESTDIR)$(SYSTEMDDIR)/wireview-daemon.service
	install -Dm644 99-wireview-monitor.rules $(DESTDIR)$(UDEVDIR)/99-wireview-monitor.rules
	@echo "Reloading systemd and udev..."
	-systemctl daemon-reload
	-udevadm control --reload-rules
	-udevadm trigger
	@echo ""
	@echo "Installation complete!"
	@echo "The daemon will start automatically when device is connected."
	@echo "To start manually: sudo systemctl start wireview-daemon"
	@echo "To enable on boot: sudo systemctl enable wireview-daemon"
	@echo ""
	@echo "CLI tool installed: wireview"
	@echo "  Usage: wireview --help"

uninstall:
	@echo "Uninstalling wireview-monitor..."
	-systemctl stop wireview-daemon
	-systemctl disable wireview-daemon
	rm -f $(DESTDIR)$(BINDIR)/wireview-daemon
	rm -f $(DESTDIR)$(BINDIR)/wireview
	rm -f $(DESTDIR)$(SYSTEMDDIR)/wireview-daemon.service
	rm -f $(DESTDIR)$(UDEVDIR)/99-wireview-monitor.rules
	-systemctl daemon-reload
	-udevadm control --reload-rules
	@echo ""
	@echo "Uninstallation complete!"
	@echo ""
	@echo "Config files preserved:"
	@echo "  Daemon: $(CONFDIR)/wireview-monitor.conf"
	@echo "  CLI:    ~/.config/wireview-monitor/config.conf"
	@echo ""
	@echo "To remove all configs:"
	@echo "  sudo rm $(CONFDIR)/wireview-monitor.conf"
	@echo "  rm -rf ~/.config/wireview-monitor"

clean:
	cargo clean
