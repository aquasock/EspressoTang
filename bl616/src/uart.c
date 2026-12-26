// SPDX-License-Identifier: GPL-3.0-or-later
#include "uart.h"

#include "bflb_dma.h"
#include "bflb_gpio.h"
#include "bflb_uart.h"
#include "compiler/compiler_ld.h"

// The DMA goes round this for ever, so nothing is lost while flash is erased
// with interrupts off.
#define RING 16384
static ATTR_NOCACHE_NOINIT_RAM_SECTION uint8_t s_ring[RING];
static struct bflb_dma_channel_lli_pool_s s_chain[8];
static struct bflb_device_s *s_uart, *s_dma;
static size_t s_read;

void uart_start(void)
{
    struct bflb_device_s *gpio = bflb_device_get_by_name("gpio");
    bflb_gpio_uart_init(gpio, GPIO_PIN_27, GPIO_UART_FUNC_UART1_RX);
    bflb_gpio_uart_init(gpio, GPIO_PIN_28, GPIO_UART_FUNC_UART1_TX);

    s_uart = bflb_device_get_by_name("uart1");
    struct bflb_uart_config_s config = {
        .baudrate = UART_ESPRESSO,
        .direction = UART_DIRECTION_TXRX,
        .data_bits = UART_DATA_BITS_8,
        .stop_bits = UART_STOP_BITS_1,
        .parity = UART_PARITY_NONE,
        .bit_order = UART_LSB_FIRST,
        .flow_ctrl = 0,
        .tx_fifo_threshold = 7,
        .rx_fifo_threshold = 0,
    };
    bflb_uart_init(s_uart, &config);
    bflb_uart_link_rxdma(s_uart, true);

    s_dma = bflb_device_get_by_name("dma0_ch0");
    struct bflb_dma_channel_config_s dma = {
        .direction = DMA_PERIPH_TO_MEMORY,
        .src_req = DMA_REQUEST_UART1_RX,
        .dst_req = DMA_REQUEST_NONE,
        .src_addr_inc = DMA_ADDR_INCREMENT_DISABLE,
        .dst_addr_inc = DMA_ADDR_INCREMENT_ENABLE,
        .src_burst_count = DMA_BURST_INCR1,
        .dst_burst_count = DMA_BURST_INCR1,
        .src_width = DMA_DATA_WIDTH_8BIT,
        .dst_width = DMA_DATA_WIDTH_8BIT,
    };
    bflb_dma_channel_init(s_dma, &dma);
    struct bflb_dma_channel_lli_transfer_s halves[2] = {
        { .src_addr = DMA_ADDR_UART1_RDR, .dst_addr = (uintptr_t)s_ring, .nbytes = RING / 2 },
        { .src_addr = DMA_ADDR_UART1_RDR, .dst_addr = (uintptr_t)s_ring + RING / 2, .nbytes = RING / 2 },
    };
    const int used = bflb_dma_channel_lli_reload(s_dma, s_chain, 8, halves, 2);
    bflb_dma_channel_lli_link_head(s_dma, s_chain, used);
    bflb_dma_channel_start(s_dma);
}

static size_t arrived(void)
{
    // The register can name the end of a half before it goes on to the next.
    return ((uintptr_t)bflb_dma_feature_control(s_dma, DMA_CMD_GET_LLI_DSTADDR, 0) - (uintptr_t)s_ring) % RING;
}

void uart_speed(unsigned baud)
{
    while (!bflb_uart_txempty(s_uart))
        ;
    bflb_uart_feature_control(s_uart, UART_CMD_SET_BAUD_RATE, baud);
    s_read = arrived();
}

size_t uart_read(uint8_t *out, size_t max)
{
    const size_t at = arrived();
    size_t n = 0;
    while (n < max && s_read != at) {
        out[n++] = s_ring[s_read];
        s_read = (s_read + 1) % RING;
    }
    return n;
}

void uart_write(const void *data, size_t len)
{
    bflb_uart_put(s_uart, (uint8_t *)data, len);
}
