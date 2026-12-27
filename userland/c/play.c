// SPDX-License-Identifier: GPL-2.0-or-later
// play: sound over HDMI, a Pmod I2S2 and the speaker.
//
//   play [-v PERCENT] FILE.wav...        16 or 24 bits, one or two channels
//   play [-v PERCENT] -t HZ [SECONDS]    a tone, for tests
//   play -l ...                          the file over and over, without a gap
//   play -s ...                          on the sound that is its standard input, which
//                                        the program that starts it opened, and whose
//                                        volume that one sets
//
// As loud as Settings, Audio in the launcher has it, unless told otherwise. It
// says how often there was nothing to play in time, if that happened.
#include <errno.h>
#include <fcntl.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "espresso.h"
#include "nes_settings.h"

enum { PAIRS = 4096, WAVE = 4096 };

static int16_t pairs[PAIRS][2];

static uint32_t little(const uint8_t *at, int bytes)
{
    uint32_t value = 0;
    while (bytes--)
        value = value << 8 | at[bytes];
    return value;
}

// What Settings, Audio says: the volume, and the speaker's level is set.
static unsigned set_volume(int sound)
{
    static char json[4096];
    FILE *file = fopen(ALL_SETTINGS, "rb");
    if (file) {
        json[fread(json, 1, sizeof json - 1, file)] = 0;
        fclose(file);
    }
    sound_speaker(sound, percent_setting(json, SPEAKER_KEY, SPEAKER_DEFAULT));
    return percent_setting(json, VOLUME_KEY, VOLUME_DEFAULT);
}

static const char *put(int sound, size_t count)
{
    const char *at = (const char *)pairs;
    for (size_t left = count * sizeof *pairs; left;) {
        const ssize_t n = write(sound, at, left);
        if (n < 0)
            return strerror(errno);
        at += n;
        left -= n;
    }
    return NULL;
}

static const char *finish(int sound)
{
    if (!sound_finish(sound))
        return strerror(errno);
    const unsigned gaps = sound_gaps(sound);
    if (gaps)
        printf("play: %u gaps\n", gaps);
    return NULL;
}

// NULL, or what is wrong. A loop ends with the program that started this.
static const char *play_wav(FILE *file, int sound, bool loop)
{
    uint8_t head[40];
    if (fread(head, 1, 12, file) != 12 || memcmp(head, "RIFF", 4) || memcmp(head + 8, "WAVE", 4))
        return "not a WAV file";
    unsigned kind = 0, channels = 0, rate = 0, bits = 0;
    uint32_t size;
    for (;;) {
        if (fread(head, 1, 8, file) != 8)
            return "no sound in it";
        size = little(head + 4, 4);
        if (!memcmp(head, "data", 4))
            break;
        uint32_t skip = size;
        if (!memcmp(head, "fmt ", 4) && size >= 16) {
            const size_t n = size < sizeof head ? size : sizeof head;
            if (fread(head, 1, n, file) != n)
                return "cut short";
            kind = little(head, 2);
            if (kind == 0xfffe && n >= 26)      // the real one is further on
                kind = little(head + 24, 2);
            channels = little(head + 2, 2);
            rate = little(head + 4, 4);
            bits = little(head + 14, 2);
            skip -= n;
        }
        if (fseek(file, (long)skip + (size & 1), SEEK_CUR))
            return strerror(errno);
    }
    if (kind != 1 || (bits != 16 && bits != 24) || channels < 1 || channels > 2)
        return "only 16 or 24 bits and one or two channels";
    if (!sound_rate(sound, rate))
        return "a sample rate that cannot be played";
    static uint8_t raw[PAIRS * 6];
    const size_t each = bits / 8, frame = each * channels;
    const long start = ftell(file);
    const pid_t parent = getppid();
    for (uint32_t left = size; left >= frame || loop;) {
        if (loop && getppid() != parent)
            return NULL;
        if (left < frame) {
            if (left == size)
                return "no sound in it";
            if (fseek(file, start, SEEK_SET))
                return strerror(errno);
            left = size;
        }
        const size_t most = left / frame < PAIRS ? left / frame : PAIRS;
        const size_t got = fread(raw, frame, most, file);
        for (size_t i = 0; i < got; i++)
            for (unsigned side = 0; side < 2; side++)       // the upper 16 bits
                pairs[i][side] = little(raw + i * frame + (channels == 2 ? side * each : 0) + each - 2, 2);
        const char *wrong = put(sound, got);
        if (wrong)
            return wrong;
        left -= got * frame;
        if (got < most) {   // a file cut short is played as far as it goes
            if (!loop || ferror(file))
                break;
            size -= left, left = 0;
        }
    }
    return ferror(file) ? strerror(EIO) : finish(sound);
}

static const char *play_tone(int sound, double hz, double seconds)
{
    static int16_t wave[WAVE];
    if (!sound_rate(sound, SOUND_OWN_RATE))
        return strerror(errno);
    for (int i = 0; i < WAVE; i++)
        wave[i] = lrint(16384 * sin(2 * M_PI * i / WAVE));
    const uint32_t step = hz * 4294967296.0 / SOUND_OWN_RATE;
    uint32_t at = 0;
    for (uint32_t left = seconds * SOUND_OWN_RATE; left;) {
        const size_t n = left < PAIRS ? left : PAIRS;
        for (size_t i = 0; i < n; i++, at += step)
            pairs[i][0] = pairs[i][1] = wave[at >> 20];
        const char *wrong = put(sound, n);
        if (wrong)
            return wrong;
        left -= n;
    }
    return finish(sound);
}

static int usage(void)
{
    puts("Usage: play [-v PERCENT] [-l] FILE.wav...\n       play [-v PERCENT] -t HZ [SECONDS]");
    return 2;
}

int main(int argc, char **argv)
{
    long volume = -1;
    bool loop = false, given = false;
    double hz = 0;
    int i = 1;
    for (; i + 1 < argc && argv[i][0] == '-'; i += 2) {
        char *end;
        if (!strcmp(argv[i], "-l")) {
            loop = true;
            i--;
        } else if (!strcmp(argv[i], "-s")) {
            given = true;
            i--;
        } else if (!strcmp(argv[i], "-v")) {
            volume = strtol(argv[i + 1], &end, 10);
            if (*end || end == argv[i + 1] || volume < 0 || volume > 100)
                return usage();
        } else if (!strcmp(argv[i], "-t")) {
            hz = strtod(argv[i + 1], &end);
            if (*end || !(hz >= 1 && hz <= 20000))
                return usage();
        } else {
            return usage();
        }
    }
    double seconds = 2;
    if (hz && i < argc) {
        char *end;
        seconds = strtod(argv[i], &end);
        if (*end || !(seconds > 0 && seconds <= 3600) || i + 1 < argc)
            return usage();
    } else if (!hz && (i >= argc || argv[i][0] == '-')) {
        return usage();
    }
    const int sound = given ? 0 : sound_open();
    if (sound < 0) {
        printf("play: the sound: %s\n", strerror(errno));
        return 1;
    }
    if (!given || volume >= 0) {
        const unsigned set = given ? 0 : set_volume(sound);
        sound_volume(sound, volume < 0 ? set : (unsigned)volume);
    }
    if (hz) {
        const char *wrong = play_tone(sound, hz, seconds);
        if (wrong)
            printf("play: %s\n", wrong);
        return wrong != NULL;
    }
    int status = 0;
    for (; i < argc; i++) {
        FILE *file = fopen(argv[i], "rb");
        const char *wrong = file ? play_wav(file, sound, loop) : strerror(errno);
        if (file)
            fclose(file);
        if (wrong) {
            printf("play: %s: %s\n", argv[i], wrong);
            status = 1;
        }
    }
    return status;
}
