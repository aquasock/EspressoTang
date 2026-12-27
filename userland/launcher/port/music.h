// SPDX-License-Identifier: GPL-2.0-only
#pragma once
#include <rg_system.h>
#include "nes_settings.h"

void music_start(void); // if it is on and does not play
void music_stop(void);
void music_volume(int percent);
void music_speaker(int percent);
rg_gui_event_t music_cb(rg_gui_option_t *option, rg_gui_event_t event);
rg_gui_event_t music_about_cb(rg_gui_option_t *option, rg_gui_event_t event);
