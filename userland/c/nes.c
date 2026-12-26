// SPDX-License-Identifier: GPL-2.0-or-later
// nes GAME: play it on TinyNES. The FPGA gets TinyNES's core, so this system
// stops; it is back when HOME and - are held in the game, or RECONFIG is pressed.
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

#include "espresso.h"

#define CORE "/sd/cores/tinynes.core"
#define PLAYER "/sd/cores/tinynes.play" // tools/player_file.py
#define MOST (2 << 20)                  // the player's CART_MAX
#define NEXT "/etc/next"                // what init starts first, once

// The launcher gives itself here, to be started again after the game.
static const char *launcher;

static int fail(const char *what, const char *why)
{
    fprintf(stderr, "nes: %s: %s\n", what, why);
    if (launcher) {
        // It takes the screen back, with this on it.
        fprintf(stderr, "Press a button on the pad, or wait 8 seconds.\n");
        const unsigned until = uptime_ms() + 8000;
        while (pads_held() && uptime_ms() < until)
            sleep_ms(20);
        while (!pads_held() && uptime_ms() < until)
            sleep_ms(20);
    }
    return 1;
}

static bool write_file(const char *path, int flags, const char *text)
{
    const int fd = open(path, O_WRONLY | flags, 0644);
    if (fd < 0)
        return false;
    const ssize_t size = strlen(text);
    const bool written = write(fd, text, size) == size;
    const int why = errno;
    const bool closed = close(fd) == 0;
    if (!written)
        errno = why;
    return written && closed;
}

int main(int argc, char **argv)
{
    static char game[256], request[512], next[256];
    struct stat is;
    if (argc != 2 || argv[1][0] == '-') {
        fprintf(stderr, "usage: nes GAME\n");
        return 2;
    }
    launcher = getenv("LAUNCHER");
    if (argv[1][0] == '/') {
        snprintf(game, sizeof game, "%s", argv[1]);
    } else {
        if (!getcwd(game, sizeof game))
            return fail(argv[1], strerror(errno));
        const size_t here = strlen(game);
        snprintf(game + here, sizeof game - here, "/%s", argv[1]);
    }
    if (strlen(game) == sizeof game - 1 || strchr(game, '\n'))
        return fail(argv[1], "its path cannot be used");

    uint8_t start[4] = { 0 };
    const int fd = open(game, O_RDONLY);
    if (fd < 0 || fstat(fd, &is) < 0 || stat(game, &is) < 0)
        return fail(argv[1], strerror(errno));
    if (!S_ISREG(is.st_mode))
        return fail(argv[1], "not a file");
    const ssize_t got = read(fd, start, sizeof start);
    close(fd);
    if (got != sizeof start || (memcmp(start, "NES\x1a", 4) && memcmp(start, "PK\3\4", 4)))
        return fail(argv[1], "not a NES game, nor a zip with one");
    if (is.st_size > MOST)
        return fail(argv[1], "larger than the 2 MB there is room for");
    if (stat(CORE, &is) < 0)
        return fail(CORE, strerror(errno));
    if (stat(PLAYER, &is) < 0)
        return fail(PLAYER, strerror(errno));

    if (launcher) {
        snprintf(next, sizeof next, "%s\nback\n", launcher);
        if (!write_file(NEXT, O_CREAT | O_TRUNC, next))
            return fail(NEXT, strerror(errno));
    }
    printf("Starting %s\nHold HOME and - in the game to come back.\n", strrchr(game, '/') + 1);
    fflush(stdout);
    snprintf(request, sizeof request, "%s\n%s\n%s", CORE, PLAYER, game);
    if (!write_file("/dev/core", 0, request)) {
        const int why = errno;
        if (launcher)
            unlink(NEXT);
        return fail("not started",
                    why == ENOENT || why == EOPNOTSUPP || why == ETIMEDOUT
                        ? "the BL616 does not answer, or its firmware is older. The board has to start on a wall supply"
                    : why == EILSEQ ? "a file in /sd/cores is damaged"
                                    : strerror(why));
    }
    // This system ends within the next second.
    sleep_ms(30000);
    return fail("not started", "the system has not stopped");
}
