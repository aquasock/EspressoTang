// SPDX-License-Identifier: GPL-2.0-or-later
// fbtest: a picture on the screen, from a C program.
//
//   fbtest [SECONDS]    until HOME or Ctrl-C, or for that long. A pad moves the
//                       square; its buttons change the square's colour.
//   fbtest libc         try the C library under it, with files on the card in /root
//   fbtest crash        have the screen and go wrong
#include <dirent.h>
#include <errno.h>
#include <math.h>
#include <spawn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/time.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#include "espresso.h"

enum { SIDE = 80, STEP = 8 };

static const uint32_t bars[8] = {
    0xffffff, 0xffff00, 0x00ffff, 0x00ff00, 0xff00ff, 0xff0000, 0x0000ff, 0x000000,
};

static uint32_t microseconds(void)
{
    struct timeval now;
    gettimeofday(&now, NULL);
    return now.tv_sec * 1000000u + now.tv_usec;
}

// Eight bars over red, green, blue and grey from dark to light, and a line one
// pixel wide along the screen's edge.
static uint32_t background(const struct screen *s, int x, int y)
{
    if (x == 0 || y == 0 || x == s->width - 1 || y == s->height - 1)
        return 0xff8000;
    if (y < s->height / 2)
        return bars[x * 8 / s->width];
    const uint32_t level = x * 256 / s->width;
    static const uint32_t ramps[4] = { 0x010000, 0x000100, 0x000001, 0x010101 };
    return ramps[(y - s->height / 2) * 4 / (s->height - s->height / 2)] * level;
}

static void restore(const struct screen *s, const uint32_t *picture, int left, int top)
{
    for (int y = top; y < top + SIDE; y++)
        memcpy(s->page + y * s->width + left, picture + y * s->width + left, SIDE * sizeof *picture);
}

static int show(double seconds)
{
    struct screen s;
    if (!screen_open(&s)) {
        printf("fbtest: the screen: %s\n", strerror(errno));
        return 1;
    }
    const size_t size = s.width * s.height * sizeof(uint32_t);
    uint32_t *picture = malloc(size);
    if (!picture) {
        printf("fbtest: no memory for a picture\n");
        return 1;
    }
    for (int y = 0; y < s.height; y++)
        for (int x = 0; x < s.width; x++)
            picture[y * s.width + x] = background(&s, x, y);

    uint32_t start = microseconds();
    memcpy(s.page, picture, size);
    const uint32_t copy_us = microseconds() - start;
    screen_show(&s);
    memcpy(s.page, picture, size);

    int x = (s.width - SIDE) / 2, y = (s.height - SIDE) / 2;
    int drawn[2][2] = { { x, y }, { x, y } };
    uint32_t frames = 0, longest = 0;
    start = microseconds();
    uint32_t last = start;
    while (last - start < seconds * 1e6) {
        const uint32_t held = pads_held();
        if (held & PAD_HOME)
            break;
        x += ((held & PAD_RIGHT) ? STEP : 0) - ((held & PAD_LEFT) ? STEP : 0);
        y += ((held & PAD_DOWN) ? STEP : 0) - ((held & PAD_UP) ? STEP : 0);
        x = x < 0 ? 0 : x > s.width - SIDE ? s.width - SIDE : x;
        y = y < 0 ? 0 : y > s.height - SIDE ? s.height - SIDE : y;
        int *was = drawn[frames & 1];
        restore(&s, picture, was[0], was[1]);
        was[0] = x;
        was[1] = y;
        const uint32_t colour = (held & 0x3fff) ? 0xff8000 : 0x808080;
        for (int line = y; line < y + SIDE; line++)
            for (int i = x; i < x + SIDE; i++)
                s.page[line * s.width + i] = colour;
        if (!screen_show(&s)) {
            printf("fbtest: show: %s\n", strerror(errno));
            return 1;
        }
        frames++;
        const uint32_t now = microseconds();
        if (now - last > longest)
            longest = now - last;
        last = now;
    }
    screen_close(&s);
    free(picture);
    printf("fbtest: %lu frames, %.2f a second, longest %.1f ms, whole picture copied in %.1f ms\n",
           (unsigned long)frames, frames / ((last - start) / 1e6), longest / 1e3, copy_us / 1e3);
    return 0;
}

static int failed;

static void check(const char *what, int ok)
{
    printf("%-24s %s\n", what, ok ? "ok" : "FAILED");
    failed |= !ok;
}

static int started;
__attribute__((constructor)) static void before_main(void) { started = 1; }

static int ordered(const void *a, const void *b) { return *(const int *)a - *(const int *)b; }

static int try_library(void)
{
    char text[64];
    check("constructor", started);
    snprintf(text, sizeof text, "%d %s %.3f %08x %lld", -42, "word", 3.14159, 0xbeefu, 1234567890123LL);
    check("printf", !strcmp(text, "-42 word 3.142 0000beef 1234567890123"));
    check("sqrt", fabs(sqrt(2.0) - 1.41421356) < 1e-8);
    check("getenv", getenv("PATH") && strstr(getenv("PATH"), "/bin"));

    char *block = malloc(1 << 20);
    check("malloc", block != NULL);
    if (block)
        memset(block, 0x5a, 1 << 20);
    char *volatile none = malloc(64 << 20);     // volatile, or the compiler leaves it out
    check("too much", none == NULL && errno == ENOMEM);
    int all = 1;
    for (int i = 0; i < 200; i++) {             // more than there is, if none came back
        char *part = malloc(100000 + i);
        all &= part != NULL;
        free(part);
    }
    check("free", all && block && block[0] == 0x5a && block[(1 << 20) - 1] == 0x5a);
    free(block);

    int numbers[] = { 5, 3, 9, 1 };
    qsort(numbers, 4, sizeof *numbers, ordered);
    check("qsort", numbers[0] == 1 && numbers[3] == 9);

    const char *path = "/root/fbtest.1", *other = "/root/fbtest.2";
    FILE *f = fopen(path, "w");
    int ok = f != NULL;
    for (int i = 0; f && i < 1000; i++)
        ok &= fprintf(f, "%d\n", i) > 0;
    ok &= f && !fclose(f);
    check("write a file", ok);
    struct stat about;
    check("stat", !stat(path, &about) && about.st_size == 3890 && S_ISREG(about.st_mode));
    f = fopen(path, "a+");
    ok = f && fputs("end\n", f) >= 0 && !fseek(f, 3886, SEEK_SET) && fgets(text, sizeof text, f)
        && !strcmp(text, "999\n") && fgets(text, sizeof text, f) && !strcmp(text, "end\n");
    check("append, seek and read", ok);
    if (f)
        fclose(f);
    check("rename", !rename(path, other) && stat(path, &about) && errno == ENOENT && !stat(other, &about));
    check("remove", !remove(other) && !fopen(other, "r") && errno == ENOENT);
    check("mkdir", !mkdir(path, 0755) && !stat(path, &about) && S_ISDIR(about.st_mode) && !remove(path));

    // The kernel counts in ticks of 10 ms, the one that has begun among them.
    const unsigned before = uptime_ms();
    const uint32_t us = microseconds();
    sleep_ms(50);
    const unsigned slept = uptime_ms() - before;
    const uint32_t took = microseconds() - us;
    check("time", slept >= 40 && slept < 100 && took > 40000 && took < 100000);

    int programs = 0, itself = 0;
    DIR *dir = opendir("/bin");
    for (struct dirent *entry; dir && (entry = readdir(dir));) {
        programs += entry->d_type == DT_REG;
        itself += !strcmp(entry->d_name, "fbtest");
    }
    check("directories", dir && !closedir(dir) && programs > 50 && itself == 1);
    check("no directory", !opendir("/none") && errno == ENOENT);
    char here[64], small[1];
    check("where it is", getcwd(here, sizeof here) == here && here[0] == '/' && !access(here, F_OK) &&
          !getcwd(small, sizeof small) && errno == ERANGE);
    check("access and rmdir", !access("/bin/sh", X_OK) && access("/none", F_OK) && rmdir("/bin/sh") && errno == ENOTDIR);

    extern char **environ;
    char *const words[] = { "sh", "-c", "exit 7", NULL };
    int status = 0;
    pid_t child;
    ok = !posix_spawn(&child, "/bin/sh", NULL, NULL, words, environ) && waitpid(child, &status, 0) == child;
    check("run a program", ok && WIFEXITED(status) && WEXITSTATUS(status) == 7);
    ok = posix_spawn(&child, "/none", NULL, NULL, words, environ) == ENOENT;
    check("no program, no child", ok && waitpid(-1, &status, 0) == -1 && errno == ECHILD);
    check("the console", isatty(0) && isatty(1) && console_typed() == 0);
    return failed;
}

int main(int argc, char **argv)
{
    const char *what = argc > 1 ? argv[1] : "";
    if (!strcmp(what, "libc"))
        return try_library();
    if (!strcmp(what, "crash")) {
        struct screen s;
        if (!screen_open(&s))
            return 1;
        for (int i = 0; i < s.width * s.height; i++)
            s.page[i] = 0x800000;
        screen_show(&s);
        sleep_ms(500);
        *(volatile int *)0 = 1;
        return 1;
    }
    char *end = NULL;
    const double seconds = argc > 1 ? strtod(what, &end) : INFINITY;
    if (argc > 2 || (end && (*end || end == what)) || !(seconds > 0)) {
        printf("usage: fbtest [SECONDS | libc | crash]\n");
        return 2;
    }
    return show(seconds);
}
