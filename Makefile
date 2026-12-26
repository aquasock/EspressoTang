# SPDX-License-Identifier: GPL-3.0-or-later
TARGET := riscv32imc-unknown-none-elf/release
KERNEL := target/$(TARGET)/espressotang
APPS   := $(basename $(notdir $(wildcard userland/apps/src/bin/*.rs)))

# rustup's cargo, which reads rust-toolchain.toml; a distribution's lacks the
# target.
export PATH := $(HOME)/.cargo/bin:$(PATH)

.PHONY: all userland run install console
all: userland
	cargo build --release --locked
	python3 tools/check_image.py $(KERNEL)
	sha256sum $(KERNEL)
	python3 tools/kernel_file.py $(KERNEL) build/kernel.bin

# Every program goes into the kernel's image, for init to put in /bin.
userland:
	cd userland && cargo build --release --locked
	rm -rf build/bin build/c/bin build/launcher/bin && mkdir -p build/bin
	cp $(APPS:%=userland/target/$(TARGET)/%) build/bin/
	$(MAKE) -C userland/c
	$(MAKE) -C userland/launcher
	cp build/c/bin/* build/launcher/bin/launcher build/bin/
	python3 tools/check_image.py build/bin/* | tail -n 3

# The board in one-wire mode, a core loaded.
run: all
	python3 tools/one_wire.py boot $(KERNEL)

# Join the system that is already running, with nothing built or loaded.
console:
	@python3 tools/one_wire.py console

# Run it, and have the board start it from the SD card from now on.
install: all
	python3 tools/install_kernel.py $(KERNEL)
