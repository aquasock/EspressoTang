// SPDX-License-Identifier: GPL-3.0-or-later
#include <stdint.h>
int bflb_flash_erase(uint32_t at, uint32_t len);
int bflb_flash_write(uint32_t at, uint8_t *data, uint32_t len);
int bflb_flash_read(uint32_t at, uint8_t *data, uint32_t len);
