// SPDX-License-Identifier: GPL-2.0-or-later
// What nes.c, gbc.c, snes.c and n64.c have in common. NAME [--resume] GAME: play it in another core, from
// its save state if so asked. The FPGA gets that core, so this system stops; it is back
// when HOME and - are held in the game, or RECONFIG is pressed.
// Then init starts `NAME --saves`, which puts what was saved on the card.
//
// Each defines, before this: NAME, SYSTEM, for what is said, CORE, PLAYER unless the core is
// the whole console, ROOM and ROOM_SAID, the largest game, and LEAVE if that is done otherwise; and after it what is below under "Its own".
#pragma once
#include <errno.h>
#include <fcntl.h>
#include <spawn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>

#include "espresso.h"

#define SAVE_MOST (192 << 10)           // bl616/src/play.h
#define NEXT "/etc/next"                // what init starts first, once
#define LAST "/etc/game.last"           // the path of the game last started, and its folder

// What is saved, by the BL616's names, and where it goes, as TinyTang has it: a folder in
// each of these for each system.
static const struct {
    const char *name, *called, *folder, *ending;
} kinds[] = {
    { "battery", "battery save", "/sd/media/saves", ".sav" },
    { "state", "save state", "/sd/media/states", ".state" },
    { "clock", "cartridge's clock", "/sd/media/saves", ".rtc" },
};
enum { BATTERY, STATE, CLOCK, KINDS };

#ifndef LEAVE
#define LEAVE "Hold HOME and - in the game to come back."
#endif

// Its own: whether a file that starts so, with zeros behind its end, can be a game; the name of the folders of a game;
// the player's settings in hex; and whether games have a clock to keep.
#define START 0x108
static bool is_game(const uint8_t start[START]);
static const char *folder_of(const char *game);
static void settings_text(char *to, size_t size);
static bool has_clock(void);
#ifdef PLAYER
#define made_of(game, why) (game)
#else
#define PLAYER "-"
// The file that the core gets for the game, or why there is none.
static const char *made_of(const char *game, const char **why);
#endif

// The launcher gives itself here, to be started again after the game.
static const char *launcher;

// The screen is black on the way from the launcher to the game and back. The console
// has it again once somebody has closed it.
static void show_text(void)
{
    if (launcher)
        close(open("/dev/fb", O_RDWR));
}

static void hold(void)
{
    if (!launcher)
        return;
    show_text();
    // It takes the screen back, with this on it.
    fprintf(stderr, "Press a button on the pad, or wait 8 seconds.\n");
    const unsigned until = uptime_ms() + 8000;
    while (pads_held() && uptime_ms() < until)
        sleep_ms(20);
    while (!pads_held() && uptime_ms() < until)
        sleep_ms(20);
}

static int fail(const char *what, const char *why)
{
    fprintf(stderr, NAME ": %s: %s\n", what, why);
    hold();
    return 1;
}

static uint32_t crc32(uint32_t crc, const uint8_t *data, size_t size)
{
    crc = ~crc;
    while (size--) {
        crc ^= *data++;
        for (int i = 0; i < 8; i++)
            crc = crc >> 1 ^ (crc & 1 ? 0xedb88320 : 0);
    }
    return ~crc;
}

static bool write_file(const char *path, int flags, const void *data, size_t size)
{
    const int fd = open(path, O_WRONLY | flags, 0644);
    if (fd < 0)
        return false;
    size_t done = 0;
    while (done < size) {
        const ssize_t n = write(fd, (const char *)data + done, size - done);
        if (n <= 0)
            break;
        done += n;
    }
    const int why = errno;
    const bool closed = close(fd) == 0;
    if (done < size)
        errno = why;
    return done == size && closed;
}

// How much of a file there is, at most `most` of it in `to`; -1 if it is not there.
static long read_file(const char *path, void *to, size_t most)
{
    const int fd = open(path, O_RDONLY);
    if (fd < 0)
        return -1;
    size_t done = 0;
    ssize_t n;
    while (done < most && (n = read(fd, (char *)to + done, most - done)) > 0)
        done += n;
    close(fd);
    return done;
}

// The game's name with another ending, in the folder for it.
static bool save_path(char *to, size_t size, int kind, const char *folder, const char *game)
{
    const char *name = strrchr(game, '/') + 1, *dot = strrchr(name, '.');
    const int length = dot && dot > name ? dot - name : (int)strlen(name);
    // With room for the name it is written under at first.
    return snprintf(to, size, "%s/%s/%.*s%s", kinds[kind].folder, folder, length, name, kinds[kind].ending) + 6 < (int)size;
}

// ---- After a game.

// NULL if it is on the card now.
static const char *store(int kind, const char *of, const char *game, const uint8_t *data, size_t size, uint32_t crc)
{
    static uint8_t back[SAVE_MOST + 1];
    char path[256], part[256 + 6], folder[64];
    if (!save_path(path, sizeof path, kind, of, game))
        return "its name is too long";
    if (read_file(path, back, sizeof back) == (long)size && !memcmp(back, data, size))
        return NULL;
    snprintf(folder, sizeof folder, "%s/%s", kinds[kind].folder, of);
    for (char *slash = strchr(folder + 4, '/');; slash = strchr(slash + 1, '/')) {
        if (slash)
            *slash = 0;
        if (mkdir(folder, 0755) < 0 && errno != EEXIST)
            return strerror(errno);
        if (!slash)
            break;
        *slash = '/';
    }
    snprintf(part, sizeof part, "%s.part", path);
    if (!write_file(part, O_CREAT | O_TRUNC, data, size)) {
        const int why = errno;
        unlink(part);
        return strerror(why);
    }
    // From the card: what a file has is not kept in memory.
    sync();
    if (read_file(part, back, sizeof back) != (long)size || crc32(0, back, size) != crc) {
        unlink(part);
        return "the card does not hold what was written";
    }
    if (rename(part, path) < 0) {
        const int why = errno;
        unlink(part);
        return strerror(why);
    }
    sync();
    return NULL;
}

// Fetch what the BL616 keeps. False, having said why, if there is something and it
// is not on the card. `quiet` leaves out that there is none.
static bool saves(bool quiet)
{
    static char list[1024], game[256];
    static uint8_t data[SAVE_MOST + 1];
    long n = -1;
    for (int attempt = 0; attempt < (quiet ? 1 : 5) && (n = bl616("core kept", list, sizeof list - 1)) < 0; attempt++)
        sleep_ms(300);
    if (n < 0) {
        if (!quiet)
            fprintf(stderr, NAME ": the BL616 does not answer, so it is not known whether there are saves\n");
        return quiet;
    }
    list[n < (long)sizeof list ? n : (long)sizeof list - 1] = 0;
    const long length = read_file(LAST, game, sizeof game - 1);
    game[length > 0 ? length : 0] = 0;
    // It may be of a system with another program.
    char *of = strchr(game, '\n');
    if (of)
        *of++ = 0;

    bool good = true, any = false, ended_well = true;
    for (char *line = strtok(list, "\n"); line; line = strtok(NULL, "\n")) {
        if (!strncmp(line, "wrong ", 6)) {
            fprintf(stderr, NAME ": the last game went wrong: %s\n", line + 6);
            ended_well = false;
            continue;
        }
        for (int kind = 0; kind < KINDS; kind++) {
            unsigned long tag, size, crc;
            const size_t name = strlen(kinds[kind].name);
            if (strncmp(line, kinds[kind].name, name) ||
                sscanf(line + name, " %lx %lu %lx", &tag, &size, &crc) != 3)
                continue;
            any = true;
            const char *why = NULL;
            char ask[32];
            snprintf(ask, sizeof ask, "core kept %s", kinds[kind].name);
            if (game[0] != '/' || !of || crc32(0, (uint8_t *)game, strlen(game)) != tag)
                why = "it is not known which game it is of";
            else if (bl616(ask, data, sizeof data) != (long)size || size > SAVE_MOST || crc32(0, data, size) != crc)
                why = "it did not arrive whole from the BL616";
            else
                why = store(kind, of, game, data, size, crc);
            if (why) {
                good = false;
                fprintf(stderr, NAME ": the %s is NOT on the card: %s\n", kinds[kind].called, why);
            } else {
                printf(NAME ": %s kept: %s, %lu bytes\n", kinds[kind].called, strrchr(game, '/') + 1, size);
            }
        }
    }
    fflush(stdout);
    if (good)
        bl616("core stored", NULL, 0);
    else
        fprintf(stderr, NAME ": the BL616 has it until the next game or until the power is off. `" NAME " --saves` tries again\n");
    if (!any && !quiet && ended_well)
        printf(NAME ": nothing new was saved\n");
    fflush(stdout);
    if (!good || !ended_well)
        quiet ? show_text() : hold();
    return good;
}

// `NAME --saves [LAUNCHER]`
static int after(void)
{
    extern char **environ;
    const bool good = saves(false);
    if (!launcher)
        return !good;
    // tools/one_wire.py looks for this, as for init's line at the start.
    puts(NAME ": the launcher again; Ctrl-C or its Quit for the shell");
    fflush(stdout);
    char *const words[] = { (char *)launcher, "back", NULL };
    pid_t child;
    int status = 0;
    const int why = posix_spawn(&child, launcher, NULL, NULL, words, environ);
    if (why) {
        fprintf(stderr, NAME ": %s: %s\n", launcher, strerror(why));
        return 1;
    }
    waitpid(child, &status, 0);
    return WEXITSTATUS(status);
}

int main(int argc, char **argv)
{
    static char game[256], last[300], request[2048], next[256], paths[KINDS][256];
    struct stat is;
    if (argc >= 2 && argc <= 3 && !strcmp(argv[1], "--saves")) {
        launcher = argv[2];
        return after();
    }
    const bool resume = argc == 3 && !strcmp(argv[1], "--resume");
    if (resume)
        argv++, argc--;
    if (argc != 2 || argv[1][0] == '-') {
        fprintf(stderr, "usage: " NAME " [--resume] GAME\n       " NAME " --saves\n");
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

    uint8_t start[START] = { 0 };
    if (stat(game, &is) < 0)
        return fail(argv[1], strerror(errno));
    if (!S_ISREG(is.st_mode))
        return fail(argv[1], "not a file");
    if (read_file(game, start, sizeof start) < 4 || (!is_game(start) && memcmp(start, "PK\3\4", 4)))
        return fail(argv[1], "not a " SYSTEM " game, nor a zip with one");
    if (is.st_size > ROOM)
        return fail(argv[1], "larger than the " ROOM_SAID " there is room for");
    if (stat(CORE, &is) < 0)
        return fail(CORE, strerror(errno));
    if (PLAYER[0] != '-' && stat(PLAYER, &is) < 0)
        return fail(PLAYER, strerror(errno));
    // What could not be stored before is lost from here on.
    saves(true);
    for (int kind = 0; kind < KINDS; kind++) {
        if (!save_path(paths[kind], sizeof paths[kind], kind, folder_of(game), game))
            return fail(argv[1], "its name is too long");
        if (stat(paths[kind], &is) < 0 && errno == ENOENT)
            strcpy(paths[kind], "-");
    }
    if (resume && paths[STATE][0] == '-')
        return fail(argv[1], "it has no save state to resume");

    const char *wrong = NULL, *made = made_of(game, &wrong);
    if (wrong)
        return fail(argv[1], wrong);
    static char settings[129];
    settings_text(settings, sizeof settings);

    snprintf(next, sizeof next, "/bin/" NAME "\n--saves\n%s\n", launcher ? launcher : "");
    if (!launcher)
        next[strlen(next) - 1] = 0;
    snprintf(last, sizeof last, "%s\n%s", game, folder_of(game));
    if (!write_file(LAST, O_CREAT | O_TRUNC, last, strlen(last)))
        return fail(LAST, strerror(errno));
    if (!write_file(NEXT, O_CREAT | O_TRUNC, next, strlen(next)))
        return fail(NEXT, strerror(errno));
    printf("Starting %s\n" LEAVE "\n", strrchr(game, '/') + 1);
    fflush(stdout);
    snprintf(request, sizeof request, "%s\n%s\n%s\n%s\n%s\nof %s\nsettings %s%s%s%s", CORE, PLAYER, made, paths[BATTERY], paths[STATE],
             game, settings, resume ? "\nresume" : "", has_clock() && paths[CLOCK][0] != '-' ? "\nclock " : "",
             has_clock() && paths[CLOCK][0] != '-' ? paths[CLOCK] : "");
    if (!write_file("/dev/core", 0, request, strlen(request))) {
        const int why = errno;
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
