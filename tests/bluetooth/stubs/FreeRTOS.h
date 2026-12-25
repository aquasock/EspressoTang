// SPDX-License-Identifier: GPL-3.0-or-later
// Enough of the SDK for bl616/src/store.c on a PC.
#include <stdint.h>
typedef int StaticSemaphore_t;
typedef int *SemaphoreHandle_t;
#define portMAX_DELAY 0
#define taskENTER_CRITICAL()
#define taskEXIT_CRITICAL()
#define xSemaphoreCreateMutexStatic(space) (space)
#define xSemaphoreTake(lock, time) (void)(lock)
#define xSemaphoreGive(lock) (void)(lock)
