// SPDX-License-Identifier: GPL-2.0-only
#include <espresso.h>
#include <string.h>

// A picture of the screen takes 450 KB, and a theme's are twice that while
// they are unpacked.
const unsigned heap_size = 16 << 20;

// `launcher back`: a game has been played, and the system started again since.
bool launcher_back;

void app_main(void);

int main(int argc, char **argv)
{
    launcher_back = argc == 2 && !strcmp(argv[1], "back");
    app_main();
}
