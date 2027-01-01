# SPDX-License-Identifier: GPL-2.0-or-later
#
# The programs in C, one file each, with newlib from the RISC-V GCC.
#
#   make                  build $(BUILD)/bin/*
#
# Not linked with libc/, which is under GPL-3.0-or-later: a program under
# version 2 alone can be built here.

include common.mk

PROGRAMS   := fbtest gbc n64 nes play snes
CFLAGS     += -Wall -Wextra -Werror

.PHONY: all
all: $(PROGRAMS:%=$(BUILD)/bin/%)
.SECONDARY:

$(BUILD)/bin/%: $(BUILD)/%.o $(START) c.ld
	@mkdir -p $(@D)
	$(LINK)

$(BUILD)/%.o: %.c Makefile common.mk
	@mkdir -p $(@D)
	$(CC) $(CFLAGS) -c -o $@ $<

$(BUILD)/%.o: %.S Makefile common.mk
	@mkdir -p $(@D)
	$(CC) $(FLAGS) -c -o $@ $<

# For zips, from retro-go, which the launcher is made of.
LAUNCHER   := $(ROOT)/build/launcher
MINIZ      := $(LAUNCHER)/retro-go/components/retro-go/libs/miniz
ZIP        := -I$(MINIZ) -DMINIZ_NO_STDIO -DMINIZ_NO_TIME -DMINIZ_NO_DEFLATE_APIS -DMINIZ_NO_ARCHIVE_APIS -DMINIZ_NO_ZLIB_APIS

$(LAUNCHER)/got: $(wildcard ../launcher/get.sh ../launcher/patches/* ../launcher/port/*.*)
	$(MAKE) -C ../launcher BUILD=$(LAUNCHER) $@

$(BUILD)/snes.o $(BUILD)/n64.o: CFLAGS += $(ZIP)
$(BUILD)/snes.o $(BUILD)/n64.o: $(LAUNCHER)/got

$(BUILD)/miniz.o: $(LAUNCHER)/got Makefile common.mk
	@mkdir -p $(@D)
	$(CC) $(CFLAGS) $(ZIP) -w -c -o $@ $(MINIZ)/miniz.c

$(BUILD)/bin/snes $(BUILD)/bin/n64: $(BUILD)/miniz.o

-include $(wildcard $(BUILD)/*.d)
