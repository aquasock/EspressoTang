// SPDX-License-Identifier: GPL-3.0-or-later
// Commands from EspressoOS, as its `bt` sends them.
#ifndef COMMAND_H
#define COMMAND_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

void command_start(void);
// A number of EspressoOS's choice, which every answer repeats, and the text.
// One that is running and only watches is stopped; any other refuses it.
void command_message(const uint8_t *data, size_t len);
// To whoever gave the command that this task runs, and otherwise nowhere.
int command_printf(const char *format, ...) __attribute__((format(printf, 1, 2)));
// The same, for bytes as they are.
void command_write(const void *data, size_t len);
// The command is not wanted any more.
bool command_stopped(void);

#endif
