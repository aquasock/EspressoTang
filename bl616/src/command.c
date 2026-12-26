// SPDX-License-Identifier: GPL-3.0-or-later
#include "command.h"


#include <stdarg.h>
#include <stdio.h>
#include <string.h>

#include "FreeRTOS.h"
#include "task.h"

#include "bridge.h"
#include "core.h"
#include "crash.h"
#include "frame.h"
#include "store.h"
#include "tang_ble.h"
#include "tang_btpad_hooks.h"
#include "wifi.h"

#define ARGS 16

static TaskHandle_t s_task;
static char s_line[LINK_DATA_MAX + 1];
static uint8_t s_number;
static volatile bool s_running, s_stop;

static void answer(uint8_t type, uint8_t number, const void *data, size_t len)
{
    uint8_t out[LINK_DATA_MAX];
    out[0] = number;
    memcpy(out + 1, data, len);
    link_send(type, out, 1 + len);
}

void command_write(const void *data, size_t len)
{
    const uint8_t *p = data;
    if (xTaskGetCurrentTaskHandle() != s_task)
        return;
    for (size_t at = 0; at < len; at += LINK_DATA_MAX - 1)
        answer(MSG_OUTPUT, s_number, p + at, len - at < LINK_DATA_MAX - 1 ? len - at : LINK_DATA_MAX - 1);
}

int command_printf(const char *format, ...)
{
    static char text[1024]; // the command task's only
    if (xTaskGetCurrentTaskHandle() != s_task)
        return 0;
    va_list args;
    va_start(args, format);
    int n = vsnprintf(text, sizeof(text), format, args);
    va_end(args);
    if (n >= (int)sizeof(text))
        n = sizeof(text) - 1;
    command_write(text, n);
    return n;
}

bool command_stopped(void)
{
    return s_stop;
}

static int radio(int argc, char **argv)
{
    if (argc == 2 && (!strcmp(argv[1], "on") || !strcmp(argv[1], "off"))) {
        const bool off = argv[1][1] == 'f';
        if (!off && !start_allowed(START_BLUETOOTH))
            start_forgive(START_BLUETOOTH);
        if (!radio_choose(off ? RADIO_OFF : RADIO_BLUETOOTH)) {
            command_printf("radio: NOT SAVED\n");
            return 1;
        }
        if (off || radio_now() == RADIO_WIFI) {
            command_printf("radio: %s from the next power-up on\n", radio_name(off ? RADIO_OFF : RADIO_BLUETOOTH));
            return 0;
        }
        return tang_ble_radio_start(true) != 0;
    }
    const radio_t is = radio_now(), next = radio_next(wifi_has_network());
    command_printf("radio: %s%s%s\n", radio_name(is), is != next ? "; from the next power-up on " : "",
                   is != next ? radio_name(next) : "");
    if (!start_allowed(START_BLUETOOTH))
        command_printf("radio: Bluetooth's last two starts failed; `bt radio on` tries again\n");
    return argc != 1;
}

static int status(int argc, char **argv)
{
    radio(1, argv);
    cmd_ble(argc, argv);
    tang_btpad_cmd(1, argv);
    char crash[160];
    if (crash_text(crash, sizeof(crash)))
        command_printf("%s", crash);
    return 0;
}

static int scan(int argc, char **argv)
{
    if (argc > 1 && !strcmp(argv[1], "classic"))
        return tang_btscan_cmd(argc - 1, argv + 1);
    return cmd_blescan(argc, argv);
}

// For tests.
static int crash(int argc, char **argv)
{
    // "radio": as if the radio's last two starts had failed.
    if (argc == 2 && !strcmp(argv[1], "radio")) {
        start_trying(START_BLUETOOTH);
        start_trying(START_BLUETOOTH);
    }
    if (argc == 2 && !strcmp(argv[1], "wifi")) {
        start_trying(START_WIFI);
        start_trying(START_WIFI);
    }
    command_printf("crashing\n");
    vTaskDelay(pdMS_TO_TICKS(200));
    __builtin_trap();
}

static const struct {
    const char *name;
    int (*run)(int argc, char **argv);
    const char *help;
} s_commands[] = {
    { "status", status, "the radio, pairings and devices" },
    { "scan", scan, "[classic] [seconds]: devices in range" },
    { "keyboard", cmd_blekbd, "pair [name] | watch | on | off | forget" },
    { "mouse", cmd_blemouse, "pair [name] | watch | on | off | forget" },
    { "combo", cmd_blecombo, "the same, for a keyboard and mouse in one" },
    { "gamepad", tang_btpad_cmd, "pair | watch | on N | off N | forget N" },
    { "wifi", wifi_command, NULL }, // EspressoOS's `wifi` sends these,
    { "radio", radio, "on | off: whether Bluetooth starts at power-up" },
    { "details", cmd_details, "on | off: how keyboards and mice are set up" },
    { "core", core_command, NULL }, // EspressoOS's `core` sends these
    { "crash", crash, NULL },
};

static int run(char *line)
{
    char *argv[ARGS + 1];
    int argc = 0;
    for (char *word = strtok(line, " \t\r\n"); word && argc < ARGS; word = strtok(NULL, " \t\r\n"))
        argv[argc++] = word;
    argv[argc] = NULL;
    if (argc == 0)
        return status(0, argv);
    for (size_t i = 0; i < sizeof(s_commands) / sizeof(s_commands[0]); i++)
        if (!strcmp(argv[0], s_commands[i].name))
            return s_commands[i].run(argc, argv);
    for (size_t i = 0; i < sizeof(s_commands) / sizeof(s_commands[0]); i++)
        if (s_commands[i].help)
            command_printf("  bt %-9s %s\n", s_commands[i].name, s_commands[i].help);
    return strcmp(argv[0], "help") != 0;
}

static void command(void *arg)
{
    (void)arg;
    // The console and the update are there first, whatever the radio does.
    vTaskDelay(pdMS_TO_TICKS(1500));
    radio_begin(wifi_load());
    tang_ble_boot(); // without the radio it only reads the pairings
    if (radio_now() == RADIO_WIFI)
        wifi_boot();
    for (;;) {
        ulTaskNotifyTake(pdTRUE, portMAX_DELAY);
        const uint8_t code = (uint8_t)run(s_line);
        const uint8_t number = s_number;
        memset(s_line, 0, sizeof(s_line)); // there may be a password in it
        s_running = false;
        answer(MSG_DONE, number, &code, 1);
    }
}

void command_message(const uint8_t *data, size_t len)
{
    if (len == 0)
        return;
    if (s_running) {
        static const char busy[] = "bl616: the last command is still running\n";
        const uint8_t code = 1;
        s_stop = true;
        if (len > 1) {
            answer(MSG_OUTPUT, data[0], busy, sizeof(busy) - 1);
            answer(MSG_DONE, data[0], &code, 1);
        }
        return;
    }
    if (len == 1) // only to stop one
        return;
    s_number = data[0];
    memcpy(s_line, data + 1, len - 1);
    s_line[len - 1] = '\0';
    s_stop = false;
    s_running = true;
    xTaskNotifyGive(s_task);
}

void command_start(void)
{
    xTaskCreate(command, "command", 4096, NULL, 5, &s_task);
}
