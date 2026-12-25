// SPDX-License-Identifier: GPL-3.0-or-later
// EspressoTang's firmware for the Tang Console's BL616. It gives EspressoOS
// what the FPGA cannot do, the radio, and gives a PC the console over USB.
#include <stdio.h>

#include "FreeRTOS.h"
#include "semphr.h"
#include "task.h"
#include "bflb_gpio.h"
#include "bflb_mtimer.h"
#include "board.h"
#include "mm.h"

#include "bridge.h"
#include "command.h"
#include "frame.h"
#include "input.h"
#include "uart.h"
#include "tang_ble.h"
#include "update.h"
#include "usb.h"

// High gives the SD card to the BL616 (record BRD-001). It is the FPGA's.
#define CARD_SELECT GPIO_PIN_16

static SemaphoreHandle_t s_uart_lock;

void to_usb(const void *data, size_t len)
{
    if (!usb_service())
        usb_write(data, len);
}

// EspressoOS empties the FPGA's 512-byte buffer every 10 ms. With at most
// PACE_BURST bytes at once and PACE_RATE more each millisecond it never fills.
// The boot ROM and a loader read all the time and need no pacing.
#define PACE_BURST 264
#define PACE_RATE 20

void to_fpga(const void *data, size_t len)
{
    static uint64_t since;
    static size_t level;
    xSemaphoreTake(s_uart_lock, portMAX_DELAY);
    while (bridge.linked) {
        const uint64_t now = bflb_mtimer_get_time_ms();
        const uint64_t gone = (now - since) * PACE_RATE;
        level = gone < level ? level - gone : 0;
        since = now;
        if (level == 0 || level + len <= PACE_BURST) {
            level += len;
            break;
        }
        vTaskDelay(1);
    }
    uart_write(data, len);
    xSemaphoreGive(s_uart_lock);
}

size_t status_text(char *out, size_t max)
{
    const int n = snprintf(out, max,
        "bl616 %s\nup %u s\nfree %u bytes\nsd card %s\nconsole %s\ndamaged messages %u\nradio %s\n",
        FIRMWARE_VERSION, (unsigned)(bflb_mtimer_get_time_ms() / 1000), (unsigned)kfree_size(0),
        bflb_gpio_read(bflb_device_get_by_name("gpio"), CARD_SELECT) ? "held by the bl616" : "left to the fpga",
        bridge.linked ? "in messages" : "plain", (unsigned)bridge.bad,
        tang_ble_radio_text());
    return n < (int)max ? (size_t)n : max - 1;
}

static void from_fpga(void *arg)
{
    static uint8_t bytes[1024];
    (void)arg;
    for (;;) {
        size_t n;
        while ((n = uart_read(bytes, sizeof(bytes))))
            bridge_from_fpga(bytes, n);
        vTaskDelay(1);
    }
}

static void from_usb(void *arg)
{
    static uint8_t bytes[LINK_DATA_MAX];
    (void)arg;
    for (;;) {
        const size_t n = usb_read(bytes, sizeof(bytes));
        if (n == 0)
            vTaskDelay(1);
        else if (usb_service())
            update_feed(bytes, n);
        else {
            bridge_from_usb(bytes, n);
        }
    }
}

int main(void)
{
    board_init();
    struct bflb_device_s *gpio = bflb_device_get_by_name("gpio");
    bflb_gpio_init(gpio, CARD_SELECT, GPIO_OUTPUT | GPIO_INPUT | GPIO_PULLDOWN | GPIO_SMT_EN | GPIO_DRV_0);
    bflb_gpio_reset(gpio, CARD_SELECT);

    s_uart_lock = xSemaphoreCreateMutex();
    uart_start();
    usb_start();
    xTaskCreate(from_fpga, "from fpga", 1024, NULL, 20, NULL);
    xTaskCreate(from_usb, "from usb", 1536, NULL, 10, NULL);
    input_start();
    command_start(); // and then the radio
    vTaskStartScheduler();
    for (;;)
        ;
}
