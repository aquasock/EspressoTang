# SPDX-License-Identifier: GPL-2.0-or-later
#
# The programs in C, one file each, with newlib from the RISC-V GCC.
#
#   make                  build $(BUILD)/bin/*
#
# Not linked with libc/, which is under GPL-3.0-or-later: a program under
# version 2 alone can be built here.

include common.mk

PROGRAMS   := fbtest gbc nes play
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

-include $(wildcard $(BUILD)/*.d)
