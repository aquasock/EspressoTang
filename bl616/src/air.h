// SPDX-License-Identifier: GPL-3.0-or-later
// How Bluetooth and Wi-Fi share the BL616's one antenna.
#pragma once

#include <stdbool.h>

// Of the paired devices: is any connected and running, being connected, or away
// and to be taken back.
struct air_links {
    bool running, starting, away;
};

// Often, once Wi-Fi has started; `wifi`: it has joined a network.
void air_step(bool wifi);
// `bt air`, for measuring.
int air_command(int argc, char **argv);
