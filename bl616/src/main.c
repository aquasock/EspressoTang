// SPDX-License-Identifier: GPL-3.0-or-later
// EspressoTang's firmware for the Tang Console's BL616. It gives EspressoOS
// what the FPGA cannot do, the radio, and gives a PC the console over USB.
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "FreeRTOS.h"
#include "queue.h"
#include "semphr.h"
#include "task.h"
#include "bflb_gpio.h"
#include "bflb_mtimer.h"
#include "board.h"
#include "mm.h"

#include "bridge.h"
#include "command.h"
#include "core.h"
#include "flow.h"
#include "frame.h"
#include "input.h"
#include "play.h"
#include "store.h"
#include "uart.h"
#include "tang_ble.h"
#include "update.h"
#include "usb.h"
#include "wifi.h"

// High gives the SD card to the BL616 (record BRD-001). It is the FPGA's.
#define CARD_SELECT GPIO_PIN_16

static SemaphoreHandle_t s_uart_lock;

void to_usb(const void *data, size_t len)
{
    if (!usb_service())
        usb_write(data, len);
}

static flow_t s_flow; // in a critical section

void fpga_taken(uint32_t count)
{
    taskENTER_CRITICAL();
    flow_taken(&s_flow, count, bflb_mtimer_get_time_ms());
    taskEXIT_CRITICAL();
}

static void write_fpga(uint8_t type, const void *data, size_t len)
{
    xSemaphoreTake(s_uart_lock, portMAX_DELAY);
    // The boot ROM and a loader read all the time.
    while (bridge.linked && type != MSG_HELLO) {
        taskENTER_CRITICAL();
        const bool now = flow_send(&s_flow, len, bflb_mtimer_get_time_ms());
        taskEXIT_CRITICAL();
        if (now)
            break;
        vTaskDelay(1);
    }
    uart_write(data, len);
    if (type == MSG_HELLO) {
        taskENTER_CRITICAL();
        flow_start(&s_flow);
        taskEXIT_CRITICAL();
    }
    xSemaphoreGive(s_uart_lock);
}

// The task that reads the UART must not wait for room, since it is the one that
// hears of it. Another sends what it has to say.
typedef struct {
    uint8_t type;
    uint16_t len;
    uint8_t wire[FRAME_WIRE(LINK_DATA_MAX)];
} reply_t;
static QueueHandle_t s_replies;
static TaskHandle_t s_reader;

static void replies(void *arg)
{
    static reply_t reply;
    (void)arg;
    for (;;)
        if (xQueueReceive(s_replies, &reply, portMAX_DELAY) == pdTRUE)
            write_fpga(reply.type, reply.wire, reply.len);
}

void to_fpga(uint8_t type, const void *data, size_t len)
{
    if (playing())
        return;
    if (xTaskGetCurrentTaskHandle() != s_reader) {
        write_fpga(type, data, len);
        return;
    }
    static reply_t reply;
    reply.type = type;
    reply.len = len;
    memcpy(reply.wire, data, len);
    xQueueSend(s_replies, &reply, 0);
}

void core_say(const char *text)
{
    to_fpga(0, text, strlen(text));
}

void core_wait(unsigned ms)
{
    vTaskDelay(ms ? pdMS_TO_TICKS(ms) : 0);
}

void play_uart(bool tinynes)
{
    xSemaphoreTake(s_uart_lock, portMAX_DELAY);
    uart_speed(tinynes ? UART_TINYNES : UART_ESPRESSO);
    xSemaphoreGive(s_uart_lock);
}

size_t play_read(uint8_t *out, size_t max)
{
    return uart_read(out, max);
}

void play_write(const void *data, size_t len)
{
    uart_write(data, len);
}

uint32_t play_ms(void)
{
    return bflb_mtimer_get_time_ms();
}

// What is left for the rest in the main heap, and in the radio's own. Wi-Fi passes nothing on
// during a game and sends next to nothing.
#define SPARE (16u << 10)
#define SPARE_RADIO (8u << 10)

static uint8_t *piece_of(uint32_t size)
{
    uint8_t *p = NULL;
    if (kfree_size(MM_HEAP_OCRAM_0) > size + SPARE)
        p = kmalloc(size, MM_FLAG_HEAP_OCRAM_0 | MM_FLAG_ALIGN_CACHE);
    if (!p && kfree_size(MM_HEAP_WRAM_0) > size + SPARE_RADIO)
        p = kmalloc(size, MM_FLAG_HEAP_WRAM_0 | MM_FLAG_ALIGN_CACHE);
    return p;
}

bool play_memory(uint8_t **piece, uint32_t size)
{
    for (uint32_t at = 0; at < size; at += PLAY_PIECE) {
        uint8_t **const one = &piece[at / PLAY_PIECE];
        *one = piece_of(size - at < PLAY_PIECE ? size - at : PLAY_PIECE);
        if (*one)
            continue;
        for (uint8_t **p = piece; p < one; p++) {
            free(*p);
            *p = NULL;
        }
        return false;
    }
    return true;
}

void play_say(const char *line)
{
    to_usb(line, strlen(line));
    to_usb("\r\n", 2);
}

size_t status_text(char *out, size_t max)
{
    const int n = snprintf(out, max,
        "bl616 %s\nup %u s\nfree %u bytes, %u in the main heap with %u in one piece\nsd card %s\nconsole %s\ndamaged messages %u\nradio %s, %s\n",
        FIRMWARE_VERSION, (unsigned)(bflb_mtimer_get_time_ms() / 1000), (unsigned)kfree_size(0),
        (unsigned)kfree_size(MM_HEAP_OCRAM_0), (unsigned)kmax_free_size(MM_HEAP_OCRAM_0),
        core_loading() ? "the bl616's, which loads a core"
        : bflb_gpio_read(bflb_device_get_by_name("gpio"), CARD_SELECT) ? "held by the bl616" : "left to the fpga",
        bridge.linked ? "in messages" : "plain", (unsigned)bridge.bad,
        radio_name(radio_now()), radio_now() == RADIO_WIFI ? wifi_text() : tang_ble_radio_text());
    return n < (int)max ? (size_t)n : max - 1;
}

static void from_fpga(void *arg)
{
    static uint8_t bytes[1024];
    (void)arg;
    for (;;) {
        size_t n;
        while (!playing() && (n = uart_read(bytes, sizeof(bytes))))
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
    s_replies = xQueueCreate(8, sizeof(reply_t));
    xTaskCreate(replies, "replies", 512, NULL, 19, NULL);
    xTaskCreate(from_fpga, "from fpga", 1536, NULL, 20, &s_reader);
    xTaskCreate(from_usb, "from usb", 1536, NULL, 10, NULL);
    input_start();
    command_start(); // and then the radio
    vTaskStartScheduler();
    for (;;)
        ;
}
