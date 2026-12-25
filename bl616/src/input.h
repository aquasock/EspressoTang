// SPDX-License-Identifier: GPL-3.0-or-later
// The keyboard, mouse and gamepads, on their way to EspressoOS.
#ifndef INPUT_H
#define INPUT_H

void input_start(void);
// A keyboard's report has come, or a keyboard has gone. Every state goes on.
void input_keyboard(void);
// The same of a mouse or gamepad. What moves adds up until it is sent.
void input_changed(void);

#endif
