// SPDX-License-Identifier: GPL-3.0-or-later
// This firmware's own replacement, sent over USB by tools/bl616.py. After
// TinyTang's ports/bl616/tang_fw_update.c.
//
// The new image is first written to a spare part of the flash and checked
// there. Only then is it copied over this one, by code in RAM, since this one
// runs from the flash it erases. A power cut during that copy, some 15 s,
// leaves the BL616 needing its BOOT button; before it, nothing has changed.
//
// Sipeed's loader, below APP, and its data at 0x200000 are never written.
#include "update.h"

#include <string.h>

#include "FreeRTOS.h"
#include "task.h"
#include "bflb_flash.h"
#include "bflb_irq.h"
#include "bl616_glb.h"
#include "compiler/compiler_ld.h"

#include "bridge.h"
#include "core.h"
#include "frame.h"
#include "usb.h"

#define APP 0x40000u
#define APP_MAX 0x1C0000u
#define VENDOR_DATA 0x200000u
#define STAGING 0x210000u
#define FLASH_END 0x400000u
#define SECTOR 0x1000u
#define HEADER 0x1000u

_Static_assert(APP + APP_MAX <= VENDOR_DATA, "the image reaches Sipeed's data");
_Static_assert(STAGING >= VENDOR_DATA + SECTOR, "the staging area covers Sipeed's data");
_Static_assert(STAGING + APP_MAX <= FLASH_END, "the staging area passes the end");

// Each is answered by the same type with 0x80 added, a result byte (0 is good)
// and, for the first two, more.
enum {
    CMD_STATUS = 0x40,  // -> text
    CMD_CRC = 0x41,     // length -> CRC-32 of that much of the installed image
    CMD_BEGIN = 0x42,   // length, CRC-32
    CMD_DATA = 0x43,    // offset, bytes; in order
    CMD_COMMIT = 0x44,  // check the copy, answer, replace this firmware, reset
    CMD_RELOAD = 0x45,  // have the FPGA load the core in its flash
};
enum { OK, E_COMMAND, E_SIZE, E_HEADER, E_ORDER, E_FLASH, E_CRC, E_PLACE, E_FPGA };

static uint8_t s_hold[FRAME_WIRE(SERVICE_DATA_MAX)];
static frame_decoder_t s_decoder = { .hold = s_hold, .size = sizeof(s_hold) };

static uint32_t s_size, s_crc, s_at; // the image expected, and how far it is
static uint8_t s_a[SECTOR], s_b[SECTOR];

static uint32_t le32(const uint8_t *p)
{
    return p[0] | (uint32_t)p[1] << 8 | (uint32_t)p[2] << 16 | (uint32_t)p[3] << 24;
}

static void answer(uint8_t type, uint8_t result, const void *more, size_t len)
{
    uint8_t body[1 + LINK_DATA_MAX], wire[FRAME_WIRE(sizeof(body))];
    body[0] = result;
    memcpy(body + 1, more, len);
    usb_write(wire, frame_encode(wire, type | 0x80, body, 1 + len));
}

static bool flash_crc(uint32_t base, uint32_t size, uint32_t *crc)
{
    *crc = 0;
    for (uint32_t at = 0; at < size; at += SECTOR) {
        const uint32_t n = size - at < SECTOR ? size - at : SECTOR;
        if (bflb_flash_read(base + at, s_a, n))
            return false;
        *crc = crc32_update(*crc, s_a, n);
        taskYIELD();
    }
    return true;
}

static bool header_good(const uint8_t *h, uint32_t size)
{
    return !memcmp(h, "BFNP", 4) && !memcmp(h + 8, "FCFG", 4) && !memcmp(h + 0x64, "PCFG", 4) &&
           crc32_update(0, h, 252) == le32(h + 252) && le32(h + 0x84) + HEADER == size;
}

static uint8_t begin(uint32_t size, uint32_t crc)
{
    s_at = s_size = 0;
    if (bflb_flash_get_image_offset() != APP + HEADER)
        return E_PLACE; // not what was installed at APP: do not guess
    if (size <= HEADER || size > APP_MAX)
        return E_SIZE;
    s_size = size;
    s_crc = crc;
    return OK;
}

static uint8_t data(uint32_t at, const uint8_t *bytes, size_t len)
{
    if (at != s_at || len == 0 || len > s_size - s_at)
        return E_ORDER;
    if (at == 0 && (len < 256 || !header_good(bytes, s_size)))
        return E_HEADER;
    for (uint32_t s = (at + SECTOR - 1) & ~(SECTOR - 1); s < at + len; s += SECTOR)
        if (bflb_flash_erase(STAGING + s, SECTOR))
            return E_FLASH;
    memcpy(s_b, bytes, len); // aligned
    if (bflb_flash_write(STAGING + at, s_b, len))
        return E_FLASH;
    s_at += len;
    return OK;
}

// From RAM, with interrupts off, and calling only what is there or in ROM.
__attribute__((noinline, noreturn, optimize("no-tree-loop-distribute-patterns")))
ATTR_TCM_SECTION static void replace(uint32_t size)
{
    (void)bflb_irq_save();
    for (uint32_t at = 0; at < size; at += SECTOR) {
        for (int attempt = 0; attempt < 3; attempt++) {
            bflb_flash_read(STAGING + at, s_a, SECTOR);
            bflb_flash_erase(APP + at, SECTOR);
            bflb_flash_write(APP + at, s_a, SECTOR);
            bflb_flash_read(APP + at, s_b, SECTOR);
            uint32_t differs = 0;
            for (uint32_t i = 0; i < SECTOR; i++)
                differs |= s_a[i] ^ s_b[i];
            if (!differs)
                break;
        }
    }
    GLB_SW_POR_Reset();
    for (;;)
        ;
}

static void command(uint8_t type, const uint8_t *body, size_t len)
{
    if (type == CMD_STATUS && len == 0) {
        char text[LINK_DATA_MAX];
        answer(type, OK, text, status_text(text, sizeof(text)));
    } else if (type == CMD_CRC && len == 4) {
        const uint32_t size = le32(body);
        uint32_t crc = 0;
        const uint8_t result = size > APP_MAX ? E_SIZE : flash_crc(APP, size, &crc) ? OK : E_FLASH;
        answer(type, result, &crc, 4);
    } else if (type == CMD_BEGIN && len == 8) {
        answer(type, begin(le32(body), le32(body + 4)), NULL, 0);
    } else if (type == CMD_DATA && len > 4) {
        answer(type, data(le32(body), body + 4, len - 4), NULL, 0);
    } else if (type == CMD_RELOAD && len == 0) {
        answer(type, core_reload() ? OK : E_FPGA, NULL, 0);
    } else if (type == CMD_COMMIT && len == 0) {
        uint32_t crc;
        if (s_size == 0 || s_at != s_size) {
            answer(type, E_ORDER, NULL, 0);
        } else if (!flash_crc(STAGING, s_size, &crc)) {
            answer(type, E_FLASH, NULL, 0);
        } else if (crc != s_crc) {
            answer(type, E_CRC, NULL, 0);
        } else {
            answer(type, OK, NULL, 0);
            vTaskDelay(pdMS_TO_TICKS(100));
            replace(s_size);
        }
    } else {
        answer(type, E_COMMAND, NULL, 0);
    }
}

void update_feed(const uint8_t *data, size_t len)
{
    for (size_t i = 0; i < len; i++) {
        size_t got;
        if (frame_feed(&s_decoder, data[i], &got) == FRAME_MESSAGE)
            command(s_hold[0], s_hold + 1, got - 1);
    }
}
