// SPDX-License-Identifier: GPL-3.0-or-later
#include "bridge.h"

#include "frame.h"

// This much text between messages, and EspressoOS has gone without a word: its
// boot ROM is speaking, or the core.
#define STRAY_MAX 64

volatile bridge_state_t bridge;

static uint8_t s_hold[FRAME_WIRE(LINK_DATA_MAX)];
static frame_decoder_t s_decoder = { .hold = s_hold, .size = sizeof(s_hold) };
static size_t s_hello, s_stray;

static void send(uint8_t type, const void *data, size_t len)
{
    uint8_t wire[FRAME_WIRE(LINK_DATA_MAX)];
    to_fpga(type, wire, frame_encode(wire, type, data, len));
}

static void send_status(uint8_t type)
{
    char text[LINK_DATA_MAX];
    send(type, text, status_text(text, sizeof(text)));
}

void link_send(uint8_t type, const void *data, size_t len)
{
    if (bridge.linked)
        send(type, data, len);
}

static void message(uint8_t type, const uint8_t *data, size_t len)
{
    s_stray = 0;
    switch (type) {
    case MSG_BYE:
        bridge.linked = false;
        break;
    case MSG_CONSOLE:
        to_usb(data, len);
        break;
    case MSG_STATUS:
        send_status(MSG_STATUS);
        break;
    case MSG_COMMAND:
        command_message(data, len);
        break;
    case MSG_TAKEN:
        if (len == 4)
            fpga_taken(data[0] | data[1] << 8 | data[2] << 16 | (uint32_t)data[3] << 24);
        break;
    case MSG_FRAME:
        wifi_part(data, len);
        break;
    }
}

// Text goes to the PC as it is, the request for messages too, which a terminal
// does not show.
static void text(uint8_t byte)
{
    if (byte != (uint8_t)LINK_HELLO[s_hello])
        s_hello = 0;
    if (byte == (uint8_t)LINK_HELLO[s_hello])
        s_hello++;
    if (s_hello == sizeof(LINK_HELLO) - 1) {
        s_hello = s_stray = 0;
        s_decoder.open = false;
        bridge.linked = true;
        bridge.starts++;
        send_status(MSG_HELLO);
    } else if (bridge.linked && ++s_stray == STRAY_MAX) {
        bridge.linked = false;
    }
}

void bridge_from_fpga(const uint8_t *data, size_t len)
{
    size_t plain = 0; // where text not yet passed on starts
    for (size_t i = 0; i < len; i++) {
        size_t got;
        const frame_event_t event =
            bridge.linked ? frame_feed(&s_decoder, data[i], &got) : FRAME_TEXT;
        if (event == FRAME_TEXT) {
            text(data[i]);
            continue;
        }
        if (i > plain)
            to_usb(data + plain, i - plain);
        plain = i + 1;
        if (event == FRAME_MESSAGE)
            message(s_hold[0], s_hold + 1, got - 1);
        else if (event == FRAME_BAD)
            bridge.bad++;
    }
    if (len > plain)
        to_usb(data + plain, len - plain);
}

void bridge_from_usb(const uint8_t *data, size_t len)
{
    if (bridge.linked)
        send(MSG_CONSOLE, data, len);
    else
        to_fpga(0, data, len);
}
