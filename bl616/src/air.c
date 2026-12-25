// SPDX-License-Identifier: GPL-3.0-or-later
#include "air.h"

#include <stdlib.h>
#include <string.h>

#include "bflb_mtimer.h"
#include "btble_lib_api.h"

#include "command.h"
#include "tang_ble.h"
#include "tang_btpad_hooks.h"

// Bluetooth and Wi-Fi share one antenna, and the Bluetooth controller gives each
// kind of its traffic a priority from 0 to 15. As it starts, every Bluetooth
// link wins over Wi-Fi each time the two meet. That is often enough that the
// router drops to a slow rate, its packets become too long to fit between two
// meetings of a link, and hardly any arrive.
//
// So beside Wi-Fi a link that is up and running gives way: what it loses is sent
// again. One that is being made does not: it would time out. For devices that are
// away, the search and what follows it get a turn of their own.
#define TURN_MS 1000
#define TURNS_MS 4000

enum { CLASSIC, CONTROL, DATA, INIT, KINDS };
static const struct {
    const char *name;
    uint8_t event, usual;
} s_kinds[KINDS] = {
    [CLASSIC] = { "classic", BT_COEX_EVENT_ACL, 6 },
    [CONTROL] = { "control", BLE_EVENT_LLCP_MESSAGE, 15 },
    [DATA] = { "data", BLE_EVENT_DATA_CHANNEL_TX, 15 },
    [INIT] = { "search", BLE_EVENT_INITIATING_SCANNING, 10 },
};
static volatile bool s_by_hand;

static uint32_t get(int kind)
{
    return kind == CLASSIC ? btble_controller_get_bt_coex_priority(s_kinds[kind].event) :
                             btble_controller_get_event_priority(s_kinds[kind].event);
}

static void set(int kind, uint8_t to)
{
    if (get(kind) == to)
        return;
    if (kind == CLASSIC)
        btble_controller_set_bt_coex_priority(s_kinds[kind].event, to);
    else
        btble_controller_set_event_priority(s_kinds[kind].event, to);
}

void air_step(bool wifi)
{
    if (s_by_hand || !tang_ble_is_up())
        return;
    const struct air_links le = tang_ble_links(), pads = tang_btpad_links();
    const bool turn = bflb_mtimer_get_time_ms() % TURNS_MS < TURN_MS;
    const bool search = !wifi || turn;
    const bool le_first = !wifi || le.starting || (le.away && turn);
    const bool pads_first = !wifi || pads.starting || !pads.running || (pads.away && turn);
    set(CLASSIC, pads_first ? s_kinds[CLASSIC].usual : 0);
    set(CONTROL, le_first ? s_kinds[CONTROL].usual : 0);
    set(DATA, le_first ? s_kinds[DATA].usual : 0);
    set(INIT, search ? s_kinds[INIT].usual : 0);
}

int air_command(int argc, char **argv)
{
    if (!tang_ble_is_up()) {
        command_printf("air: the radio is off\n");
        return 1;
    }
    if (argc == 2 && !strcmp(argv[1], "auto")) {
        s_by_hand = false;
        return 0;
    }
    if (argc == 3) {
        const int to = atoi(argv[2]);
        for (int i = 0; i < KINDS; i++) {
            if (!strcmp(argv[1], s_kinds[i].name) && to >= 0 && to <= 15) {
                s_by_hand = true;
                set(i, to);
                return 0;
            }
        }
    }
    if (argc != 1) {
        command_printf("usage: bt air [auto | classic N | control N | data N | search N], N from 0 to 15\n");
        return 1;
    }
    command_printf("air: %s", s_by_hand ? "by hand" : "auto");
    for (int i = 0; i < KINDS; i++)
        command_printf(", %s %u", s_kinds[i].name, (unsigned)get(i));
    command_printf("\n");
    return 0;
}
