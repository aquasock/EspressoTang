# SPDX-License-Identifier: GPL-2.0-or-later
#
# The launcher: retro-go's, with what is here added. It is got from GitHub the
# first time and kept in build/.
#
#   make                  build $(BUILD)/bin/launcher
#
# After userland/c, whose start-up code it is linked with. retro-go is under
# GPL-2.0-only: nothing under GPL-3.0 may be linked with it.

BUILD      ?= $(abspath ../../build/launcher)
include ../c/common.mk

SOURCE     := $(BUILD)/retro-go
OURS       := get.sh $(wildcard patches/*.patch) $(wildcard port/*)
FONT       := ../../kernel/src/screen/lumen.rs
LIBRARY    := components/retro-go
FILES      := $(addprefix $(LIBRARY)/,rg_audio.c rg_display.c rg_gui.c rg_i2c.c rg_input.c \
                rg_localization.c rg_network.c rg_settings.c rg_storage.c rg_surface.c \
                rg_system.c rg_utils.c drivers/audio/dummy.c fonts/DejaVu12.c \
                fonts/DejaVu15.c fonts/VeraBold11.c fonts/VeraBold14.c fonts/basic8x8.c \
                libs/cJSON/cJSON.c libs/lodepng/lodepng.c libs/miniz/miniz.c) \
              $(addprefix launcher/main/,applications.c bookmarks.c browser.c gui.c images.c main.c)
OBJECTS    := $(FILES:%.c=$(BUILD)/%.o) $(BUILD)/main.o $(BUILD)/settings.o $(BUILD)/lumen.o

# _GNU_SOURCE for what newlib keeps from plain C11.
CFLAGS     += -w -D_GNU_SOURCE -DRG_TARGET_ESPRESSO -DRETRO_GO -DCJSON_HIDE_SYMBOLS \
              -DMINIZ_NO_STDIO \
              -DRG_PROJECT_APP='"launcher"' -DRG_PROJECT_VER='"4ced120"' \
              -DRG_BUILD_DATE='"19 January 2026"' -DRG_BUILD_INFO='"EspressoTang"' \
              $(addprefix -I$(SOURCE)/,$(LIBRARY) $(LIBRARY)/libs/cJSON \
                $(LIBRARY)/libs/lodepng $(LIBRARY)/libs/miniz launcher/main)

.PHONY: all
all: $(BUILD)/bin/launcher

$(BUILD)/bin/launcher: $(OBJECTS) $(START) ../c/c.ld
	@mkdir -p $(@D)
	$(LINK)

$(BUILD)/got: $(OURS)
	@mkdir -p $(@D)
	./get.sh $(SOURCE)
	touch $@

$(BUILD)/main.o $(BUILD)/settings.o: $(BUILD)/%.o: port/%.c $(BUILD)/got Makefile ../c/common.mk
	@mkdir -p $(@D)
	$(CC) $(CFLAGS) -c -o $@ $<

$(BUILD)/lumen.c: lumen.py $(FONT)
	@mkdir -p $(@D)
	./lumen.py $(FONT) $@

$(BUILD)/lumen.o: $(BUILD)/lumen.c $(BUILD)/got
	$(CC) $(CFLAGS) -c -o $@ $<

$(FILES:%.c=$(BUILD)/%.o): $(BUILD)/%.o: $(BUILD)/got Makefile ../c/common.mk
	@mkdir -p $(@D)
	$(CC) $(CFLAGS) -c -o $@ $(SOURCE)/$*.c

-include $(wildcard $(OBJECTS:.o=.d))
