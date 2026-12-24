# SPDX-License-Identifier: GPL-3.0-or-later
KERNEL := target/riscv32imc-unknown-none-elf/release/espressotang

.PHONY: all run
all:
	cargo build --release --locked
	python3 tools/check_image.py $(KERNEL)
	sha256sum $(KERNEL)

# The board in one-wire mode, a core loaded and its DDR3 handed over.
run: all
	python3 tools/one_wire.py boot $(KERNEL)
