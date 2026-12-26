// SPDX-License-Identifier: GPL-3.0-or-later
// The UART to the FPGA.
#ifndef UART_H
#define UART_H

#include <stddef.h>
#include <stdint.h>

#define UART_ESPRESSO 5000000 // kernel and boot ROM: fpga/core/rtl/ae350_sys.sv, UART_DIV2
#define UART_TINYNES 2000000

// Both are exact from the 40 MHz crystal.
void uart_start(void);
// What had arrived is forgotten.
void uart_speed(unsigned baud);

// Whatever has arrived, without waiting. At least every 25 ms, or some is lost.
size_t uart_read(uint8_t *out, size_t max);

void uart_write(const void *data, size_t len);

#endif
