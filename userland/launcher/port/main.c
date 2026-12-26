// SPDX-License-Identifier: GPL-2.0-only
#include <espresso.h>

// A picture of the screen takes 450 KB, and a theme's are twice that while
// they are unpacked.
const unsigned heap_size = 16 << 20;

void app_main(void);

int main(void)
{
    app_main();
}
