# SPDX-License-Identifier: GPL-2.0-or-later
#
# How a program in C is compiled and linked, with newlib from the RISC-V GCC.

ROOT       := $(abspath $(dir $(lastword $(MAKEFILE_LIST)))../..)
RUNTIME    := $(ROOT)/userland/c
BUILD      ?= $(ROOT)/build/c

# As in fpga/core/boot: from the Tang-Build checkout beside this repository.
TANG_TOOLS ?= $(abspath $(ROOT)/../Tang-Build/toolchain)
RISCV_BIN  ?= $(TANG_TOOLS)/xpack-riscv-none-elf-gcc-15.2.0-1/bin
CC         := $(RISCV_BIN)/riscv-none-elf-gcc

# No A: record CPU-001. Position-independent, for the kernel's loader.
FLAGS      := -march=rv32imc_zicsr -mabi=ilp32 -mcmodel=medany -fPIE
CFLAGS     := $(FLAGS) -O2 -std=gnu11 -ffunction-sections -fdata-sections \
              -I$(RUNTIME) -MMD -MP
# GNU ld for this target cannot make one; the Rust programs' linker can.
export PATH := $(HOME)/.cargo/bin:$(PATH)
LLD        ?= $(firstword $(wildcard $(shell rustc --print sysroot)/lib/rustlib/*/bin/rust-lld))
# notext: the C library is not position-independent in its constants, and the
# kernel relocates a program as a whole before it starts.
LINK        = $(LLD) -flavor gnu -pie --no-dynamic-linker -z notext -T $(RUNTIME)/c.ld -s \
              --gc-sections --orphan-handling=error -Map $(BUILD)/$(@F).map -o $@ \
              $(filter %.o,$^) $(LIBS)
LIBS       := $(foreach l,libm.a libc.a libgcc.a,$(shell $(CC) $(FLAGS) -print-file-name=$(l)))
# What every program is linked with.
START      := $(ROOT)/build/c/espresso.o $(ROOT)/build/c/crt0.o
