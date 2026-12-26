// SPDX-License-Identifier: GPL-3.0-or-later
// The FPGA's side of JTAG, for bl616/jtag/gowin.c.
#include <stdbool.h>
#include <stdint.h>
#include <string.h>

enum { RESET, IDLE, SEL_DR, CAP_DR, SH_DR, EX1_DR, PAU_DR, EX2_DR, UP_DR, SEL_IR, CAP_IR, SH_IR, EX1_IR, PAU_IR, EX2_IR, UP_IR };
static const uint8_t next_state[16][2] = {
    [RESET] = { IDLE, RESET }, [IDLE] = { IDLE, SEL_DR }, [SEL_DR] = { CAP_DR, SEL_IR }, [CAP_DR] = { SH_DR, EX1_DR },
    [SH_DR] = { SH_DR, EX1_DR }, [EX1_DR] = { PAU_DR, UP_DR }, [PAU_DR] = { PAU_DR, EX2_DR }, [EX2_DR] = { SH_DR, UP_DR },
    [UP_DR] = { IDLE, SEL_DR }, [SEL_IR] = { CAP_IR, RESET }, [CAP_IR] = { SH_IR, EX1_IR }, [SH_IR] = { SH_IR, EX1_IR },
    [EX1_IR] = { PAU_IR, UP_IR }, [PAU_IR] = { PAU_IR, EX2_IR }, [EX2_IR] = { SH_IR, UP_IR }, [UP_IR] = { IDLE, SEL_DR },
};
int state = PAU_IR, tck = 1, tdo, never_erased, never_done, taken, erases, reloads, wrong_moves;
unsigned status = 1u << 13, idcode = 0x1081b, bits, start_clocks, bad_order;
unsigned char bytes[1 << 20];
static unsigned ir, ir_shift, dr_shift, idle_clocks, now_ms, calls, erasing, writing, starting;

void fpga_reset(void)
{
    state = PAU_IR; tck = 1; status = 1u << 13; idcode = 0x1081b;
    never_erased = never_done = taken = erases = reloads = wrong_moves = 0;
    bits = start_clocks = bad_order = ir = idle_clocks = now_ms = calls = erasing = writing = starting = 0;
    memset(bytes, 0, sizeof(bytes));
}

static void instruction(void)
{
    if (ir != 0x02 && ir != 0x41 && ir != 0x17)
        writing = 0;
    switch (ir) {
    case 0x15: status |= 1u << 7; break;
    case 0x3a:
        status &= ~(1u << 7);
        if (bits && !(bits % 8))
            starting = 1;
        idle_clocks = 0;
        break;
    case 0x05:
        if (!(status & 1u << 7)) bad_order++;
        status &= ~(1u << 13 | 1u << 5);
        erasing = 1; idle_clocks = 0; erases++; bits = 0;
        break;
    case 0x17:
        if (!(status & 1u << 7) || !(status & 1u << 5)) bad_order++;
        writing = 1;
        break;
    case 0x3c: reloads++; break;
    }
}

static void set(unsigned out)
{
    const int up = out >> 1 & 1, tms = out & 1, tdi = out >> 3 & 1;
    if (tck && !up) // TDO changes as TCK falls
        tdo = state == SH_IR ? ir_shift & 1 : state == SH_DR ? dr_shift & 1 : 1;
    if (!tck && up) {
        switch (state) {
        case CAP_IR: ir_shift = 1; break;
        case SH_IR: ir_shift = ir_shift >> 1 | (unsigned)tdi << 7; break;
        case CAP_DR: dr_shift = ir == 0x11 ? idcode : ir == 0x41 ? status : 0; break;
        case SH_DR:
            dr_shift = dr_shift >> 1 | (unsigned)tdi << 31;
            if (writing && ir == 0x17) {
                bytes[bits / 8] |= tdi << (7 - bits % 8);
                bits++;
            }
            break;
        case IDLE:
            idle_clocks++;
            if (erasing && idle_clocks > 100000 && !never_erased) { status |= 1u << 5; erasing = 0; }
            if (starting && idle_clocks > start_clocks && !never_done) { status |= 1u << 13; starting = 0; }
            break;
        }
        state = next_state[state][tms];
        if (state == UP_IR) { ir = ir_shift; instruction(); }
        if (state == RESET) ir = 0x11;
    }
    tck = up;
}

#define GOWIN_ON_PC
static void pins_take(void) { taken = 1; }
static void pins_leave(void) { taken = 0; }
static uint64_t now(void) { if (++calls % 20 == 0) now_ms++; return now_ms; }
#define SET(value) set(value)
#define TDO() tdo
#define NOW_MS() now()
#define PAUSE() (now_ms++)
#define HOLD(turns) ((void)(turns))
#include "gowin.c"
