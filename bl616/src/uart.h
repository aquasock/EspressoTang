// SPDX-License-Identifier: GPL-3.0-or-later
// The UART to the FPGA.
#ifndef UART_H
#define UART_H

#include <stddef.h>
#include <stdint.h>

void uart_start(void);

// Whatever has arrived, without waiting. At least every 25 ms, or some is lost.
size_t uart_read(uint8_t *out, size_t max);

void uart_write(const void *data, size_t len);

#endif
