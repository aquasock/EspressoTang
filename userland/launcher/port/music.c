// SPDX-License-Identifier: GPL-2.0-only
// The music behind the launcher: one track of /sd/music, over and over until the
// board is started again, and then the next one. A game is not such a start.
// `play` plays it, on the sound that is opened here, so that the volume can be set.
#include <rg_system.h>
#include <dirent.h>
#include <errno.h>
#include <espresso.h>
#include <signal.h>
#include <spawn.h>
#include <sys/wait.h>
#include <unistd.h>
#include "music.h"

#define TRACKS RG_STORAGE_ROOT "/music"
#define THIS_START "/tmp/music" // the track, in memory: gone when the board is started
#define NS_MUSIC "music"

extern bool launcher_back;
extern char **environ;

static int sound = -1;
static pid_t player;

// In the order of their names the first after `last`, or else the first of all.
static bool next_track(const char *last, char *to, size_t size)
{
    char first[256] = "", next[256] = "";
    DIR *dir = opendir(TRACKS);
    if (!dir)
        return false;
    for (struct dirent *entry; (entry = readdir(dir));)
    {
        const char *name = entry->d_name;
        if (name[0] == '.' || !rg_extension_match(name, "wav"))
            continue;
        if (!first[0] || strcasecmp(name, first) < 0)
            snprintf(first, sizeof(first), "%s", name);
        if (strcasecmp(name, last) > 0 && (!next[0] || strcasecmp(name, next) < 0))
            snprintf(next, sizeof(next), "%s", name);
    }
    closedir(dir);
    snprintf(to, size, "%s", next[0] ? next : first);
    return to[0];
}

static bool choose_track(char *path, size_t size)
{
    char name[256] = "";
    bool same = launcher_back;
    FILE *file = fopen(THIS_START, "r");
    if (file)
    {
        same = fgets(name, sizeof(name), file) != NULL;
        fclose(file);
    }
    if (!name[0])
    {
        char *last = rg_settings_get_string(NS_MUSIC, "Track", "");
        snprintf(name, sizeof(name), "%s", last);
        free(last);
    }
    snprintf(path, size, TRACKS "/%s", name);
    if (!same || !name[0] || access(path, R_OK) != 0)
    {
        char last[256];
        strcpy(last, name);
        if (!next_track(last, name, sizeof(name)))
            return false;
        snprintf(path, size, TRACKS "/%s", name);
    }
    if ((file = fopen(THIS_START, "w")))
    {
        fputs(name, file);
        fclose(file);
    }
    rg_settings_set_string(NS_MUSIC, "Track", name);
    rg_settings_commit();
    return true;
}

bool music_on(void)
{
    return rg_settings_get_boolean(NS_MUSIC, "On", true);
}

// Without sound or tracks, or while another program has the sound, there is none.
void music_start(void)
{
    const int console = 60; // free, and there until the player has started
    char path[RG_PATH_MAX];
    if (player || !music_on() || !choose_track(path, sizeof(path)) || (sound = sound_open()) < 0)
        return;
    music_volume(rg_settings_get_number(NS_GLOBAL, VOLUME_KEY, VOLUME_DEFAULT));
    music_speaker(rg_settings_get_number(NS_GLOBAL, SPEAKER_KEY, SPEAKER_DEFAULT));
    // A program gets the standard files alone from the one that starts it
    char *const argv[] = {"play", "-s", "-l", path, NULL};
    if (dup2(0, console) != console)
        return music_stop();
    if (dup2(sound, 0) != 0 || posix_spawn(&player, "/bin/play", NULL, NULL, argv, environ) != 0)
        player = 0;
    dup2(console, 0);
    close(console);
    if (!player)
        music_stop();
}

void music_stop(void)
{
    if (player)
    {
        kill(player, SIGKILL);
        while (waitpid(player, NULL, 0) < 0 && errno == EINTR)
            ;
        player = 0;
    }
    if (sound >= 0)
        close(sound);
    sound = -1;
}

void music_volume(int percent)
{
    if (sound >= 0)
        sound_volume(sound, percent < 0 || percent > 100 ? VOLUME_DEFAULT : percent);
}

void music_speaker(int percent)
{
    if (sound >= 0)
        sound_speaker(sound, percent < 0 || percent > 100 ? SPEAKER_DEFAULT : percent);
}

rg_gui_event_t music_cb(rg_gui_option_t *option, rg_gui_event_t event)
{
    if (event == RG_DIALOG_PREV || event == RG_DIALOG_NEXT || event == RG_DIALOG_ENTER)
    {
        rg_settings_set_boolean(NS_MUSIC, "On", !music_on());
        if (music_on())
            music_start();
        else
            music_stop();
        return RG_DIALOG_REDRAW;
    }
    strcpy(option->value, music_on() ? _("On") : _("Off"));
    return RG_DIALOG_VOID;
}

// Which it is, and whose: credits.txt beside the tracks.
rg_gui_event_t music_about_cb(rg_gui_option_t *option, rg_gui_event_t event)
{
    if (event != RG_DIALOG_ENTER)
        return RG_DIALOG_VOID;
    char text[1024] = "";
    size_t used = 0;
    FILE *file = player ? fopen(THIS_START, "r") : NULL;
    if (file)
    {
        if (fgets(text, 256, file))
        {
            char *ending = strrchr(text, '.');
            strcpy(ending ? ending : text + strlen(text), "\n");
            used = strlen(text);
        }
        fclose(file);
    }
    if ((file = fopen(TRACKS "/credits.txt", "r")))
    {
        used += fread(text + used, 1, sizeof(text) - 1 - used, file);
        fclose(file);
    }
    while (used && text[used - 1] == '\n')
        used--;
    text[used] = 0;
    rg_gui_alert(option->label, used ? text : _("Nothing here yet"));
    return RG_DIALOG_REDRAW;
}
