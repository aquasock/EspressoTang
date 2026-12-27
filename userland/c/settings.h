// SPDX-License-Identifier: GPL-2.0-or-later
// The launcher's settings, in files that it writes and the programs for its systems read:
// a JSON object in each, of which only texts and numbers count.
#pragma once
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#define ALL_SETTINGS "/etc/launcher/global.json" // for all programs
#define VOLUME_KEY "Volume" // in it, as retro-go has it; percent
#define VOLUME_DEFAULT 100

// Which of `count` it is, or `otherwise`.
static inline int settings_find(const char *const *names, int count, const char *name, int otherwise)
{
    for (int i = 0; name && i < count; i++)
        if (!strcmp(names[i], name))
            return i;
    return otherwise;
}

// From behind a quote to behind the next; NULL if there is none. What is too long is cut.
static inline const char *settings_text_at(const char *at, char *to, size_t size)
{
    for (; *at && *at != '"'; at++) {
        if (*at == '\\' && !*++at)
            return NULL;
        if (size > 1)
            *to++ = *at, size--;
    }
    *to = 0;
    return *at ? at + 1 : NULL;
}

// To behind the next key, and its text or, if that is not NULL, where its number starts; NULL at the end.
static inline const char *settings_next(const char *at, char key[32], char text[32], const char **number)
{
    while ((at = strchr(at, '"'))) {
        if (!(at = settings_text_at(at + 1, key, 32)))
            return NULL;
        at += strspn(at, " \t\r\n");
        if (*at != ':')
            continue;
        at++;
        at += strspn(at, " \t\r\n");
        *text = 0;
        *number = *at == '"' ? NULL : at;
        return *at == '"' ? settings_text_at(at + 1, text, 32) : at;
    }
    return NULL;
}

// Each text of a system's own file.
static inline void settings_read(const char *json, void (*setting)(const char *key, const char *text, uint8_t *to), uint8_t *to)
{
    char key[32], text[32];
    const char *number;
    for (const char *at = json; (at = settings_next(at, key, text, &number));)
        if (!number)
            setting(key, text, to);
}

static inline uint8_t settings_volume(const char *all)
{
    char key[32], text[32], *end;
    uint8_t volume = VOLUME_DEFAULT;
    const char *number;
    for (const char *at = all; (at = settings_next(at, key, text, &number));) {
        if (!number || strcmp(key, VOLUME_KEY))
            continue;
        const long said = strtol(number, &end, 10);
        if (end != number && said >= 0 && said <= 100)
            volume = said;
    }
    return volume;
}
