# SPDX-License-Identifier: GPL-3.0-or-later
# The BL616's firmware, with Bouffalo's SDK. `make` here; tools/bl616.py puts
# it on the board. Never the SDK's `make flash`: it overwrites Sipeed's loader.
SDK_DEMO_PATH ?= $(CURDIR)
BL_SDK_BASE ?= $(abspath ../../bouffalo_sdk)
TOOLCHAIN_BIN ?= $(abspath ../../Tang-Build/toolchain/tangcore-dev/toolchain/bin)
# The commit, and a hash of what is not committed.
CHANGES := $(shell { git diff HEAD -- . ; git ls-files -o --exclude-standard . | xargs -r cat; } | sha256sum | cut -c1-7)
FIRMWARE_VERSION := $(shell git rev-parse --short HEAD)$(if $(shell git status --porcelain .),+$(CHANGES))
# The SDK's tool stamps the image with the time; this makes builds repeat.
SOURCE_DATE_EPOCH ?= 1798070400
export BL_SDK_BASE FIRMWARE_VERSION SOURCE_DATE_EPOCH
export PATH := $(TOOLCHAIN_BIN):$(PATH)

CHIP ?= bl616
BOARD ?= bl616dk
CROSS_COMPILE ?= riscv64-unknown-elf-

ifneq ($(filter flash,$(MAKECMDGOALS)),)
$(error use tools/bl616.py)
endif

include $(BL_SDK_BASE)/project.build
