// SPDX-License-Identifier: Apache-2.0
// What Bouffalo's Wi-Fi library asks of the system. The locks, timers and
// memory are from wl80211_platform.c and the sending from lwip.c, both in
// components/wireless/wl80211 of Bouffalo's SDK, Copyright (c) Bouffalo Lab.
// Changed for EspressoTang: frames go to and come from src/wifi.c as they are.
// There is no TCP/IP on this chip.
#include <assert.h>
#include <stdlib.h>
#include <string.h>

#include "FreeRTOS.h"
#include "semphr.h"
#include "task.h"
#include "timers.h"
#include "bflb_irq.h"
#include "bl616_mfg_media.h"
#include "mm.h"
#include "wl80211_mac.h"
#include "wl80211_platform.h"

#include "wifi.h"

const struct platform_feature wl80211_platform_feature[] = { { 2, 1, 1 }, { 1, 0, 0 } };

#define RX_ONE (sizeof(struct wl80211_mac_rx_desc) + CO_ALIGN4_HI(RX_MAX_AMSDU_SUBFRAME_LEN + 1))
#define RX_ALL ((CFG_BARX * CFG_REORD_BUF + 2) * RX_ONE)
const unsigned int wl80211_rx_buf_mem_len = RX_ALL;
uint32_t wl80211_rx_buf_mem[CO_ALIGN4_HI(RX_ALL) / sizeof(uint32_t)] __SHAREDRAM;

int platform_feature_index(void)
{
    return 1; // BL616: 2.4 GHz only
}

int platform_get_mac(uint8_t vif_type, uint8_t mac[6])
{
    (void)vif_type;
    return mfg_media_read_macaddr_with_lock(mac, 1);
}

uint32_t rtos_ms2tick(int ms)
{
    return pdMS_TO_TICKS(ms);
}

void rtos_lock(void)
{
    vTaskEnterCritical();
}

void rtos_unlock(void)
{
    vTaskExitCritical();
}

uint32_t rtos_now(bool isr)
{
    return isr ? xTaskGetTickCountFromISR() : xTaskGetTickCount();
}

int rtos_semaphore_create(rtos_semaphore *semaphore, int max_count, int init_count)
{
    *semaphore = xSemaphoreCreateCounting(max_count, init_count);
    return *semaphore ? 0 : -1;
}

void rtos_semaphore_delete(rtos_semaphore semaphore)
{
    vSemaphoreDelete(semaphore);
}

int rtos_semaphore_wait(rtos_semaphore semaphore, int timeout)
{
    return xSemaphoreTake(semaphore, timeout < 0 ? portMAX_DELAY : pdMS_TO_TICKS(timeout)) != pdTRUE;
}

int rtos_semaphore_signal(rtos_semaphore semaphore, bool isr)
{
    BaseType_t done, woken = pdFALSE;
    if (isr) {
        done = xSemaphoreGiveFromISR(semaphore, &woken);
        portYIELD_FROM_ISR(woken);
    } else {
        done = xSemaphoreGive(semaphore);
    }
    return done != pdTRUE;
}

int rtos_mutex_create(rtos_mutex *mutex)
{
    *mutex = xSemaphoreCreateMutex();
    return *mutex ? 0 : -1;
}

void rtos_mutex_delete(rtos_mutex mutex)
{
    vSemaphoreDelete(mutex);
}

void rtos_mutex_lock(rtos_mutex mutex)
{
    xSemaphoreTake(mutex, portMAX_DELAY);
}

void rtos_mutex_unlock(rtos_mutex mutex)
{
    xSemaphoreGive(mutex);
}

static TimerHandle_t s_timer;
extern unsigned int timeouts_handler(void);

static void timer(TimerHandle_t t)
{
    (void)t;
    xTimerChangePeriod(s_timer, timeouts_handler(), 0);
}

void rtos_timeouts_init(void)
{
    s_timer = xTimerCreate("wifi", portMAX_DELAY, pdTRUE, NULL, timer);
    configASSERT(s_timer && xTimerStart(s_timer, portMAX_DELAY) == pdPASS);
}

void rtos_timeouts_start(unsigned int delay)
{
    xTimerChangePeriod(s_timer, delay, portMAX_DELAY);
}

// The library's own frames may take what is left; ours stop at the limit.
static volatile size_t s_used;

static void *take(size_t size, size_t limit)
{
    if (limit && s_used + size > limit)
        return NULL;
    void *p = kmalloc(size, MM_FLAG_HEAP_WRAM_0);
    if (p) {
        const uintptr_t flags = bflb_irq_save();
        s_used += kmalloc_size(p);
        bflb_irq_restore(flags);
    }
    return p;
}

static void give(void *p)
{
    if (!p)
        return;
    const uintptr_t flags = bflb_irq_save();
    s_used -= kmalloc_size(p);
    bflb_irq_restore(flags);
    kfree(p);
}

void *wl80211_platform_malloc_wram(size_t size)
{
    return take(size, CONFIG_WL80211_WRAM_MEM_SIZE_LIMIT);
}

void wl80211_platform_free_wram(void *p)
{
    give(p);
}

void *wl80211_platform_malloc_wram_nolimit(size_t size)
{
    return take(size, 0);
}

void wl80211_platform_free_wram_nolimit(void *p)
{
    give(p);
}

// It says much, network names among it.
int wl80211_printf(const char *format, ...)
{
    (void)format;
    return 0;
}

void wl80211_post_event(int code, int value)
{
    wifi_event(code, value);
}

void wl80211_post_event_with_mac(int code, int value, const uint8_t mac[6])
{
    (void)mac;
    wifi_event(code, value);
}

int wl80211_lwip_init(void)
{
    return 0;
}

void wl80211_tcpip_input(uint8_t vif, void *rx, void *frame, uint32_t len, uint32_t status)
{
    (void)status;
    if (vif == WL80211_VIF_STA)
        wifi_received(frame, len);
    wl80211_mac_rx_free(rx);
}

typedef struct {
    void (*done)(void *);
    void *arg;
    uint32_t desc[(sizeof(struct wl80211_mac_tx_desc) + 3) / 4];
    uint8_t frame[];
} out_t;

static void sent(void *arg)
{
    out_t *out = arg;
    if (out->done)
        out->done(out->arg);
    give(out);
}

static int output(uint8_t vif, const void *frame, size_t len, unsigned int flags, size_t limit,
                  void (*done)(void *), void *arg)
{
    out_t *out = take(sizeof(*out) + len, limit);
    if (!out)
        return -1;
    out->done = done;
    out->arg = arg;
    memcpy(out->frame, frame, len);
    struct iovec part = { out->frame, len };
    if (wl80211_mac_tx(vif, (struct wl80211_tx_header *)out->desc, flags, &part, 1, sent, out)) {
        give(out);
        return -3;
    }
    return 0;
}

int wl80211_output_raw(uint8_t vif, void *frame, uint16_t len, unsigned int flags,
                       void (*done)(void *), void *arg)
{
    return output(vif, frame, len, flags, 0, done, arg);
}

bool wifi_output(const void *frame, size_t len)
{
    return output(WL80211_VIF_STA, frame, len, 0, CONFIG_WL80211_WRAM_MEM_SIZE_LIMIT, NULL, NULL) == 0;
}
