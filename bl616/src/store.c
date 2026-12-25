// SPDX-License-Identifier: GPL-3.0-or-later
#include "store.h"

#include <string.h>

#include "FreeRTOS.h"
#include "semphr.h"
#include "bflb_flash.h"

#include "frame.h"

#define SECTOR 0x1000u
#define MAGIC 0x54535345u // "ESST"

// Each kind has two sectors and the newer good one counts.
typedef struct {
    uint32_t magic, kind, turn, len;
    uint8_t data[STORE_MAX];
    uint32_t crc;           // of all before it, the rest of `data` zero
} record_t;

static record_t s_record;   // under the lock
static SemaphoreHandle_t s_lock;

static void lock(void)
{
    taskENTER_CRITICAL();
    if (!s_lock) {
        static StaticSemaphore_t space;
        s_lock = xSemaphoreCreateMutexStatic(&space);
    }
    taskEXIT_CRITICAL();
    xSemaphoreTake(s_lock, portMAX_DELAY);
}

static void unlock(void)
{
    xSemaphoreGive(s_lock);
}

static uint32_t place(store_kind_t kind, uint32_t turn)
{
    return STORE_BASE + (kind * 2 + turn % 2) * SECTOR;
}

static bool load(store_kind_t kind, uint32_t half)
{
    return bflb_flash_read(place(kind, half), (uint8_t *)&s_record, sizeof(s_record)) == 0 &&
           s_record.magic == MAGIC && s_record.kind == kind && s_record.len <= STORE_MAX &&
           s_record.turn % 2 == half &&
           s_record.crc == crc32_update(0, &s_record, offsetof(record_t, crc));
}

// Leaves the newest good one in s_record. Its turn, or 0 with none.
static uint32_t newest(store_kind_t kind)
{
    uint32_t turn[2];
    for (uint32_t half = 0; half < 2; half++)
        turn[half] = load(kind, half) ? s_record.turn : 0;
    const uint32_t best = turn[1] > turn[0] ? 1 : 0;
    return turn[best] && load(kind, best) ? turn[best] : 0;
}

size_t store_read(store_kind_t kind, void *data, size_t max)
{
    lock();
    size_t len = newest(kind) ? s_record.len : 0;
    if (len > max)
        len = 0;
    memcpy(data, s_record.data, len);
    unlock();
    return len;
}

bool store_write(store_kind_t kind, const void *data, size_t len)
{
    if (len > STORE_MAX)
        return false;
    lock();
    const uint32_t turn = newest(kind) + 1;
    memset(&s_record, 0, sizeof(s_record));
    s_record.magic = MAGIC;
    s_record.kind = kind;
    s_record.turn = turn;
    s_record.len = len;
    memcpy(s_record.data, data, len);
    s_record.crc = crc32_update(0, &s_record, offsetof(record_t, crc));
    const uint32_t at = place(kind, turn);
    const bool good = bflb_flash_erase(at, SECTOR) == 0 &&
                      bflb_flash_write(at, (uint8_t *)&s_record, sizeof(s_record)) == 0 &&
                      load(kind, turn % 2) && s_record.turn == turn;
    unlock();
    return good;
}

// A start of either radio takes the next of these, and marks it when it worked.
// Flash can be written without erasing where it was not.
#define TRYING 0x21595254u
#define UNTOUCHED 0xffffffffu
#define SLOTS (SECTOR / 8)

static uint32_t s_slots[SLOTS][2];     // under the lock
static int s_slot[2] = { -1, -1 };      // this start's, of each

static uint32_t log_of(start_t what)
{
    return what == START_WIFI ? STORE_WIFI_LOG : STORE_LOG;
}

static uint32_t slots_read(start_t what)
{
    if (bflb_flash_read(log_of(what), (uint8_t *)s_slots, SECTOR))
        memset(s_slots, 0xff, SECTOR);
    uint32_t n = 0;
    while (n < SLOTS && s_slots[n][0] == TRYING)
        n++;
    return n;
}

bool start_allowed(start_t what)
{
    lock();
    const uint32_t n = slots_read(what);
    const bool failed = n >= 2 && s_slots[n - 1][1] == UNTOUCHED && s_slots[n - 2][1] == UNTOUCHED;
    unlock();
    return s_slot[what] >= 0 || !failed;
}

void start_trying(start_t what)
{
    const uint32_t at = log_of(what);
    lock();
    uint32_t n = slots_read(what);
    // What is there after the last must be blank to be written.
    if (n == SLOTS || s_slots[n][0] != UNTOUCHED || s_slots[n][1] != UNTOUCHED) {
        const bool failed = n && s_slots[n - 1][1] == UNTOUCHED;
        bflb_flash_erase(at, SECTOR);
        n = 0;
        if (failed) { // still counts
            s_slots[0][0] = TRYING;
            bflb_flash_write(at, (uint8_t *)s_slots[0], 4);
            n = 1;
        }
    }
    s_slots[n][0] = TRYING;
    bflb_flash_write(at + n * 8, (uint8_t *)s_slots[n], 4);
    s_slot[what] = n;
    unlock();
}

void start_worked(start_t what)
{
    lock();
    if (s_slot[what] >= 0) {
        uint32_t done = 0;
        bflb_flash_write(log_of(what) + s_slot[what] * 8 + 4, (uint8_t *)&done, 4);
    }
    unlock();
}

void start_forgive(start_t what)
{
    lock();
    bflb_flash_erase(log_of(what), SECTOR);
    s_slot[what] = -1;
    unlock();
}

static volatile radio_t s_radio = RADIO_OFF;

radio_t radio_choice(void)
{
    uint8_t who = RADIO_BLUETOOTH;
    return store_read(STORE_RADIO, &who, 1) == 1 && who <= RADIO_WIFI ? (radio_t)who : RADIO_BLUETOOTH;
}

bool radio_choose(radio_t who)
{
    const uint8_t byte = who;
    return radio_choice() == who || store_write(STORE_RADIO, &byte, 1);
}

const char *radio_name(radio_t who)
{
    return who == RADIO_WIFI ? "Wi-Fi" : who == RADIO_BLUETOOTH ? "Bluetooth" : "neither radio";
}

radio_t radio_next(bool network)
{
    radio_t who = radio_choice();
    // Without a network it would leave the board with no keyboard for nothing.
    if (who == RADIO_WIFI && !(network && start_allowed(START_WIFI)))
        who = RADIO_BLUETOOTH;
    if (who == RADIO_BLUETOOTH && !start_allowed(START_BLUETOOTH))
        who = RADIO_OFF;
    return who;
}

void radio_begin(bool network)
{
    s_radio = radio_next(network);
}

radio_t radio_now(void)
{
    return s_radio;
}

bool radio_take(radio_t who)
{
    taskENTER_CRITICAL();
    if (s_radio == RADIO_OFF)
        s_radio = who;
    const bool has = s_radio == who;
    taskEXIT_CRITICAL();
    return has;
}
