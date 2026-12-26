# SPDX-License-Identifier: GPL-2.0-or-later
#
# The programs in C, one file each, with newlib from the RISC-V GCC.
#
#   make                  build $(BUILD)/bin/*
#
# Not linked with libc/, which is under GPL-3.0-or-later: a program under
# version 2 alone can be built here.

ROOT       := $(abspath ../..)
BUILD      ?= $(ROOT)/build/c
PROGRAMS   := fbtest

# As in fpga/core/boot: from the Tang-Build checkout beside this repository.
TANG_TOOLS ?= $(abspath $(ROOT)/../Tang-Build/toolchain)
RISCV_BIN  ?= $(TANG_TOOLS)/xpack-riscv-none-elf-gcc-15.2.0-1/bin
CC         := $(RISCV_BIN)/riscv-none-elf-gcc

# No A: record CPU-001. Position-independent, for the kernel's loader.
FLAGS      := -march=rv32imc_zicsr -mabi=ilp32 -mcmodel=medany -fPIE
CFLAGS     := $(FLAGS) -O2 -std=gnu11 -ffunction-sections -fdata-sections \
              -Wall -Wextra -Werror -I. -MMD -MP
# GNU ld for this target cannot make one; the Rust programs' linker can.
export PATH := $(HOME)/.cargo/bin:$(PATH)
LLD        ?= $(firstword $(wildcard $(shell rustc --print sysroot)/lib/rustlib/*/bin/rust-lld))
LDFLAGS    := -pie --no-dynamic-linker -z text -T c.ld -s --gc-sections \
              --orphan-handling=error
LIBS       := $(foreach l,libm.a libc.a libgcc.a,$(shell $(CC) $(FLAGS) -print-file-name=$(l)))

.PHONY: all
all: $(PROGRAMS:%=$(BUILD)/bin/%)
.SECONDARY:

$(BUILD)/bin/%: $(BUILD)/%.o $(BUILD)/espresso.o $(BUILD)/crt0.o c.ld
	@mkdir -p $(@D)
	$(LLD) -flavor gnu $(LDFLAGS) -Map $(BUILD)/$*.map -o $@ $(filter %.o,$^) $(LIBS)

$(BUILD)/%.o: %.c Makefile
	@mkdir -p $(@D)
	$(CC) $(CFLAGS) -c -o $@ $<

$(BUILD)/%.o: %.S Makefile
	@mkdir -p $(@D)
	$(CC) $(FLAGS) -c -o $@ $<

-include $(wildcard $(BUILD)/*.d)
