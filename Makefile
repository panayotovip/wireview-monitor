# wireview-pro-2-gpu Makefile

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
	@echo "Installing wireview-pro-2-gpu..."
	install -Dm755 target/release/wireview-pro-2-gpu $(DESTDIR)$(BINDIR)/wireview-pro-2-gpu
	@if [ ! -f $(DESTDIR)$(CONFDIR)/wireview-pro-2-gpu.conf ]; then \
		install -Dm644 wireview-pro-2-gpu.conf $(DESTDIR)$(CONFDIR)/wireview-pro-2-gpu.conf; \
		echo "Installed config file"; \
	else \
		echo "Config file already exists, skipping"; \
	fi
	install -Dm644 wireview-pro-2-gpu.service $(DESTDIR)$(SYSTEMDDIR)/wireview-pro-2-gpu.service
	install -Dm644 99-wireview-pro-2-gpu.rules $(DESTDIR)$(UDEVDIR)/99-wireview-pro-2-gpu.rules
	@echo "Reloading systemd and udev..."
	-systemctl daemon-reload
	-udevadm control --reload-rules
	-udevadm trigger
	@echo ""
	@echo "Installation complete!"
	@echo "The daemon will start automatically when device is connected."
	@echo "To start manually: sudo systemctl start wireview-pro-2-gpu"
	@echo "To enable on boot: sudo systemctl enable wireview-pro-2-gpu"

uninstall:
	@echo "Uninstalling wireview-pro-2-gpu..."
	-systemctl stop wireview-pro-2-gpu
	-systemctl disable wireview-pro-2-gpu
	rm -f $(DESTDIR)$(BINDIR)/wireview-pro-2-gpu
	rm -f $(DESTDIR)$(SYSTEMDDIR)/wireview-pro-2-gpu.service
	rm -f $(DESTDIR)$(UDEVDIR)/99-wireview-pro-2-gpu.rules
	-systemctl daemon-reload
	-udevadm control --reload-rules
	@echo ""
	@echo "Uninstallation complete!"
	@echo "Config file preserved at $(CONFDIR)/wireview-pro-2-gpu.conf"
	@echo "To remove config: sudo rm $(CONFDIR)/wireview-pro-2-gpu.conf"

clean:
	cargo clean
