// SPDX-License-Identifier: GPL-3.0-or-later
#include "input.h"

#include <string.h>

#include "FreeRTOS.h"
#include "queue.h"
#include "task.h"
#include "bflb_mtimer.h"

#include "bridge.h"
#include "frame.h"
#include "store.h"
#include "tang_ble.h"
#include "tang_btpad.h"

#define KEYBOARD_REPORT 8
#define RADIO_GOOD_MS 5000

static QueueHandle_t s_keyboard;
static TaskHandle_t s_task;

void input_changed(void)
{
    if (s_task)
        xTaskNotifyGive(s_task);
}

void input_keyboard(void)
{
    uint8_t report[KEYBOARD_REPORT];
    if (!s_keyboard)
        return;
    tang_ble_keyboard(report);
    if (xQueueSend(s_keyboard, report, 0) != pdTRUE) {
        // Never lose the last state, or a key would stay held.
        uint8_t oldest[KEYBOARD_REPORT];
        xQueueReceive(s_keyboard, oldest, 0);
        xQueueSend(s_keyboard, report, 0);
    }
    input_changed();
}

static void le16(uint8_t *out, int value)
{
    out[0] = (uint8_t)value;
    out[1] = (uint8_t)((unsigned)value >> 8);
}

static int within(int value, int most)
{
    return value > most ? most : value < -most ? -most : value;
}

static void send_mouse(void)
{
    static uint8_t held;
    tang_mouse_t m;
    tang_ble_mouse(&m);
    if (!m.dx && !m.dy && !m.wheel && !m.pressed && m.buttons == held)
        return;
    held = m.buttons;
    uint8_t out[8] = { m.buttons, m.pressed };
    le16(out + 2, within(m.dx, 32767));
    le16(out + 4, within(m.dy, 32767));
    le16(out + 6, within(m.wheel, 32767));
    link_send(MSG_MOUSE, out, sizeof(out));
}

static void send_pad(int pad, bool always)
{
    static uint8_t last[TANG_BTPAD_PADS][13];
    tang_btpad_input_t in;
    uint8_t out[13] = { (uint8_t)pad };
    if (tang_btpad_input(pad, &in)) {
        out[1] = 1;
        le16(out + 2, in.buttons);
        out[4] = in.hat;
        le16(out + 5, in.lx);
        le16(out + 7, in.ly);
        le16(out + 9, in.rx);
        le16(out + 11, in.ry);
    }
    if (!always && !memcmp(out, last[pad], sizeof(out)))
        return;
    memcpy(last[pad], out, sizeof(out));
    link_send(MSG_PAD, out, sizeof(out));
}

static void input(void *arg)
{
    uint64_t up_since = 0;
    uint32_t starts = 0;
    bool marked = false;
    (void)arg;
    for (;;) {
        ulTaskNotifyTake(pdTRUE, pdMS_TO_TICKS(200));
        // EspressoOS has started: it knows nothing of what is held.
        const bool fresh = bridge.starts != starts;
        starts = bridge.starts;
        uint8_t report[KEYBOARD_REPORT];
        while (xQueueReceive(s_keyboard, report, 0) == pdTRUE)
            link_send(MSG_KEYBOARD, report, sizeof(report));
        send_mouse();
        for (int pad = 0; pad < TANG_BTPAD_PADS; pad++)
            send_pad(pad, fresh);

        if (!marked && !strcmp(tang_ble_radio_text(), "up")) {
            const uint64_t now = bflb_mtimer_get_time_ms();
            if (!up_since)
                up_since = now;
            else if (now - up_since > RADIO_GOOD_MS) {
                start_worked(START_BLUETOOTH);
                marked = true;
            }
        }
    }
}

void input_start(void)
{
    s_keyboard = xQueueCreate(32, KEYBOARD_REPORT);
    xTaskCreate(input, "input", 1024, NULL, 18, &s_task);
}
