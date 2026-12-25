// SPDX-License-Identifier: GPL-3.0-or-later
// After TinyTang's ports/bl616/tang_crash.c. The linker puts the __wrap_
// functions in the place of the SDK's (CMakeLists.txt).
#include "crash.h"

#include <stdio.h>
#include <string.h>

#include "FreeRTOS.h"
#include "task.h"
#include "bflb_flash.h"
#include "bflb_irq.h"
#include "bl616_glb.h"
#include "csi_core.h"

#include "store.h"

#define MAGIC 0x48535243u

typedef struct {
    uint32_t magic, cause, pc, value;
    char kind[16], task[16], version[24];
} crash_t;

static crash_t s_crash;

static void end(const char *kind, uint32_t cause, uint32_t pc, uint32_t value, const char *task)
{
    (void)bflb_irq_save();
    static bool inside;
    if (!inside) {
        inside = true;
        s_crash = (crash_t){ .magic = MAGIC, .cause = cause, .pc = pc, .value = value };
        strncpy(s_crash.kind, kind, sizeof(s_crash.kind) - 1);
        strncpy(s_crash.task, task ? task : "?", sizeof(s_crash.task) - 1);
        strncpy(s_crash.version, FIRMWARE_VERSION, sizeof(s_crash.version) - 1);
        bflb_flash_erase(STORE_CRASH, 0x1000);
        bflb_flash_write(STORE_CRASH, (uint8_t *)&s_crash, sizeof(s_crash));
    }
    GLB_SW_POR_Reset();
    for (;;)
        ;
}

static const char *task_name(void)
{
    return xTaskGetSchedulerState() == taskSCHEDULER_NOT_STARTED ? "start" : pcTaskGetName(NULL);
}

bool crash_text(char *out, size_t max)
{
    crash_t c;
    if (bflb_flash_read(STORE_CRASH, (uint8_t *)&c, sizeof(c)) || c.magic != MAGIC)
        return false;
    c.kind[sizeof(c.kind) - 1] = c.task[sizeof(c.task) - 1] = c.version[sizeof(c.version) - 1] = '\0';
    snprintf(out, max, "last crash: %s %u at %08x, %08x, in \"%s\", firmware %s\n", c.kind,
             (unsigned)c.cause, (unsigned)c.pc, (unsigned)c.value, c.task, c.version);
    return true;
}

void __real_exception_entry(uintptr_t *regs);
void __wrap_exception_entry(uintptr_t *regs)
{
    const uint32_t cause = __get_MCAUSE();
    const uint32_t code = cause & 0x3ff;
    if (code == 8 || code == 11) // an environment call: FreeRTOS's
        __real_exception_entry(regs);
    else
        end("trap", code, __get_MEPC(), __get_MTVAL(), task_name());
}

// How the Bluetooth controller's library ends. These two are no errors.
void __real_platform_reset(uint32_t error);
void __wrap_platform_reset(uint32_t error)
{
    if (error == 0xC3C3C3C3u || error == 0xA5A5A5A5u)
        __real_platform_reset(error);
    else
        end("controller", 0, (uint32_t)__builtin_return_address(0), error, task_name());
}

void vAssertCalled(void)
{
    end("assert", 0, (uint32_t)__builtin_return_address(0), 0, task_name());
}

void vApplicationStackOverflowHook(TaskHandle_t task, char *name)
{
    (void)task;
    end("stack", 0, 0, 0, name);
}

// The caller gets NULL and says so.
void vApplicationMallocFailedHook(void)
{
}
