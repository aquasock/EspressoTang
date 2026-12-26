// SPDX-License-Identifier: Apache-2.0
// The FPGA's configuration over JTAG, from the BL616's pins.
//
// After "GPIO JTAG programmer for Gowin GW5A and GW2A", (c) 2025.2, nand2mario,
// Apache-2.0, based in part on openFPGALoader by Gwenhael Goavec-Merou, as
// TinyTang has it in ports/bl616/tang_jtag_programmer.c. Changed for
// EspressoTang: for the GW5AST-138 alone, without the general state machine and
// the file reading, with limits on every wait, and with all of it going through
// the pins' common output register.
#include "gowin.h"

// GPIO 0 to 3.
#define TMS (1u << 0)
#define TCK (1u << 1)
#define TDO_PIN 2
#define TDI (1u << 3)

#ifndef GOWIN_ON_PC // tests/core has an FPGA of its own
#include "FreeRTOS.h"
#include "task.h"
#include "bflb_gpio.h"
#include "bflb_mtimer.h"

// A pin so configured follows its bit in OUT. No other pin is, so the others do
// not see what is written there.
#define PIN(n) (*(volatile uint32_t *)(0x200008c4u + 4 * (n)))
#define OUT (*(volatile uint32_t *)0x20000ae4u)
#define FOLLOWS_OUT (1u << 22 | 0xbu << 8 | 1u << 6 | 1u << 1 | 3u << 2)

static void pins_take(void)
{
    bflb_gpio_init(bflb_device_get_by_name("gpio"), TDO_PIN, GPIO_INPUT | GPIO_FLOAT | GPIO_SMT_EN | GPIO_DRV_3);
    OUT = TMS | TCK;
    PIN(0) = PIN(1) = PIN(3) = FOLLOWS_OUT;
}

static void pins_leave(void)
{
    struct bflb_device_s *gpio = bflb_device_get_by_name("gpio");
    for (int pin = 0; pin < 4; pin++)
        bflb_gpio_deinit(gpio, pin);
}

#define SET(value) (OUT = (value))
#define TDO() bflb_gpio_read(bflb_device_get_by_name("gpio"), TDO_PIN)
#define NOW_MS() bflb_mtimer_get_time_ms()
#define PAUSE() vTaskDelay(1)
#define HOLD(turns) do { for (unsigned t = (turns); t; t--) __asm__ volatile("nop"); } while (0)
#endif

enum {
    NOOP = 0x02,
    ERASE_SRAM = 0x05,
    XFER_DONE = 0x09,
    READ_IDCODE = 0x11,
    INIT_ADDR = 0x12,
    CONFIG_ENABLE = 0x15,
    XFER_WRITE = 0x17,
    CONFIG_DISABLE = 0x3a,
    RELOAD = 0x3c,
    AFTER_ERROR = 0x3f,
    STATUS = 0x41,
};
#define BAD_COMMAND (1u << 1)
#define TIMED_OUT (1u << 3)
#define SECOND_BOOT_FAILED (1u << 4)
#define ERASED (1u << 5)
#define EDITING (1u << 7)
#define DONE (1u << 13)

#define WAIT_MS 2000

uint32_t gowin_seen[GOWIN_SEEN];
// openFPGALoader's number; 10,000 are enough on the board. With 5,000 the FPGA says
// that it is cleared, and then finds a bad command in the core it is sent.
uint32_t gowin_clocks = 150000;
bool gowin_forget;

// Some 2 MHz, so that TDO has time to answer.
static bool clock(bool tms, bool tdi)
{
    const uint32_t out = (tms ? TMS : 0) | (tdi ? TDI : 0);
    SET(out);
    HOLD(10);
    SET(out | TCK);
    HOLD(10);
    return TDO();
}

// From Run-Test/Idle and back. TDO's bits, first in bit 0.
static uint32_t shift(bool instruction, uint32_t bits, int count)
{
    uint32_t got = 0;
    clock(true, true);
    if (instruction)
        clock(true, true);
    clock(false, true);
    clock(false, true);
    for (int i = 0; i < count; i++)
        got |= (uint32_t)clock(i == count - 1, bits >> i & 1) << i;
    clock(true, true);
    clock(false, true);
    return got;
}

static void idle(int clocks)
{
    while (clocks-- > 0)
        clock(false, false);
}

static void idle_ms(uint32_t ms)
{
    const uint64_t end = NOW_MS() + ms;
    while (NOW_MS() < end)
        idle(100);
}

static void command(uint8_t code)
{
    shift(true, code, 8);
    idle(6);
}

static uint32_t read_register(uint8_t code)
{
    command(code);
    return shift(false, ~0u, 32);
}

static bool wait_for(uint32_t mask, uint32_t value)
{
    const uint64_t end = NOW_MS() + WAIT_MS;
    while ((read_register(STATUS) & mask) != value) {
        if (NOW_MS() > end)
            return false;
        PAUSE();
    }
    return true;
}

bool gowin_open(void)
{
    pins_take();
    for (int i = 0; i < 6; i++)
        clock(true, true); // Test-Logic-Reset from anywhere
    clock(false, true);
    return read_register(READ_IDCODE) == GOWIN_IDCODE;
}

void gowin_close(void)
{
    pins_leave();
}

static bool erase(void)
{
    if (gowin_forget || (read_register(STATUS) & (BAD_COMMAND | TIMED_OUT | SECOND_BOOT_FAILED))) {
        command(CONFIG_ENABLE);
        command(AFTER_ERROR);
        command(CONFIG_DISABLE);
        command(NOOP);
        command(READ_IDCODE);
        command(NOOP);
        idle(125 * 8);
    }
    command(CONFIG_ENABLE);
    if (!wait_for(EDITING, EDITING))
        return false;
    command(ERASE_SRAM);
    command(NOOP);
    idle(gowin_clocks);
    if (!wait_for(ERASED, ERASED))
        return false;
    command(XFER_DONE);
    command(NOOP);
    command(CONFIG_DISABLE);
    command(NOOP);
    if (!wait_for(EDITING, 0))
        return false;
    command(NOOP);
    return true;
}

bool gowin_erase(void)
{
    // This FPGA needs it twice.
    gowin_seen[0] = read_register(STATUS);
    const bool good = erase() && erase();
    gowin_seen[1] = read_register(STATUS);
    return good;
}

void gowin_begin(void)
{
    command(CONFIG_ENABLE);
    command(INIT_ADDR);
    command(XFER_WRITE);
    // To Shift-DR, and stay there.
    clock(true, true);
    clock(false, true);
    clock(false, true);
}

void gowin_send(const uint8_t *bytes, size_t len, bool last, unsigned hold)
{
    // Most significant bit first. An interrupt only makes a clock longer.
    for (size_t i = 0; i < len; i++) {
        const uint32_t b = bytes[i], end = last && i == len - 1 ? TMS : 0;
#define BIT(tdi, tms) do { const uint32_t v = (tdi) | (tms); SET(v); HOLD(hold); SET(v | TCK); HOLD(hold); } while (0)
        BIT(b >> 4 & TDI, 0);
        BIT(b >> 3 & TDI, 0);
        BIT(b >> 2 & TDI, 0);
        BIT(b >> 1 & TDI, 0);
        BIT(b & TDI, 0);
        BIT(b << 1 & TDI, 0);
        BIT(b << 2 & TDI, 0);
        BIT(b << 3 & TDI, end);
#undef BIT
    }
    if (last) {
        clock(true, true);
        clock(false, true);
    }
}

bool gowin_finish(void)
{
    gowin_seen[2] = read_register(STATUS);
    command(CONFIG_DISABLE);
    command(NOOP);
    // It takes a moment, and clocks, to start.
    idle_ms(2);
    const bool good = wait_for(DONE, DONE);
    gowin_seen[3] = read_register(STATUS);
    return good;
}

void gowin_reload(void)
{
    command(RELOAD);
    command(NOOP);
    idle_ms(100);
}
