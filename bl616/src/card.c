// SPDX-License-Identifier: GPL-3.0-or-later
#include "card.h"

#include "FreeRTOS.h"
#include "task.h"
#include "bflb_gpio.h"
#include "board.h"
#include "sdh_sd.h"

// High gives the SD card to the BL616 (record BRD-001).
#define CARD_SELECT GPIO_PIN_16

static struct sd_card_s s_card;
static struct sdh_host_s s_host;
static bool s_mine;

bool card_take(void)
{
    board_sdh_gpio_init();
    bflb_gpio_set(bflb_device_get_by_name("gpio"), CARD_SELECT);
    s_mine = true;
    vTaskDelay(pdMS_TO_TICKS(30));
    // The driver leaves the card at 3.3 V, so the FPGA can start it again.
    return sdh_sd_card_init(&s_card, &s_host) >= 0;
}

bool card_read(void *to, uint32_t first, uint32_t count)
{
    return first < s_card.block_count && count <= s_card.block_count - first &&
           sdh_sd_read_blocks(&s_card, to, first, count) >= 0;
}

void card_give(void)
{
    if (!s_mine)
        return;
    sdh_sd_deinit(&s_card);
    bflb_gpio_reset(bflb_device_get_by_name("gpio"), CARD_SELECT);
    s_mine = false;
}
