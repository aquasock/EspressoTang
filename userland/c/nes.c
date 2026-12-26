// SPDX-License-Identifier: GPL-2.0-or-later
// nes GAME: for now, say which game it was given.
#include <errno.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>

#include "espresso.h"

int main(int argc, char **argv)
{
    struct stat is;
    if (argc != 2 || argv[1][0] == '-') {
        fprintf(stderr, "usage: nes GAME\n");
        return 2;
    }
    if (stat(argv[1], &is) < 0) {
        fprintf(stderr, "nes: %s: %s\n", argv[1], strerror(errno));
        return 1;
    }
    if (!S_ISREG(is.st_mode)) {
        fprintf(stderr, "nes: %s: not a file\n", argv[1]);
        return 1;
    }
    printf("nes: %s, %ld bytes\nPlaying it comes next. Press a button on the pad, or wait 5 seconds.\n",
           argv[1], (long)is.st_size);
    const unsigned until = uptime_ms() + 5000;
    while (pads_held() && uptime_ms() < until)
        sleep_ms(20);
    while (!pads_held() && uptime_ms() < until)
        sleep_ms(20);
    return 0;
}
