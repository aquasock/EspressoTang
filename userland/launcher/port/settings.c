// SPDX-License-Identifier: GPL-2.0-only
// Settings, the menu on HOME, and the menus in it. B and HOME close them.
#include <rg_system.h>
#include "music.h"
#include "nes_settings.h"

// In components/retro-go/rg_gui.c. They keep what is set in global.json.
rg_gui_event_t show_clock_cb(rg_gui_option_t *option, rg_gui_event_t event);
rg_gui_event_t timezone_cb(rg_gui_option_t *option, rg_gui_event_t event);
rg_gui_event_t language_cb(rg_gui_option_t *option, rg_gui_event_t event);
// In launcher/main/main.c, in launcher.json.
rg_gui_event_t start_with_board_cb(rg_gui_option_t *option, rg_gui_event_t event);
rg_gui_event_t start_screen_cb(rg_gui_option_t *option, rg_gui_event_t event);
rg_gui_event_t toggle_tabs_cb(rg_gui_option_t *option, rg_gui_event_t event);
rg_gui_event_t show_covers_cb(rg_gui_option_t *option, rg_gui_event_t event);
rg_gui_event_t scroll_mode_cb(rg_gui_option_t *option, rg_gui_event_t event);
rg_gui_event_t quit_cb(rg_gui_option_t *option, rg_gui_event_t event);

static rg_gui_event_t reset_cb(rg_gui_option_t *option, rg_gui_event_t event)
{
    if (event != RG_DIALOG_ENTER)
        return RG_DIALOG_VOID;
    if (rg_gui_confirm(_("Reset all settings?"), NULL, false))
    {
        rg_storage_delete(RG_BASE_PATH_CACHE);
        rg_settings_reset();
        rg_system_restart();
    }
    return RG_DIALOG_REDRAW;
}

static rg_gui_event_t open_general(rg_gui_option_t *option, rg_gui_event_t event)
{
    if (event != RG_DIALOG_ENTER)
        return RG_DIALOG_VOID;
    const rg_gui_option_t options[] = {
        {0, _("Show clock"),   "-", RG_DIALOG_FLAG_NORMAL, &show_clock_cb},
        {0, _("Timezone"),     "-", RG_DIALOG_FLAG_NORMAL, &timezone_cb},
        {0, _("Language"),     "-", RG_DIALOG_FLAG_NORMAL, &language_cb},
        {0, _("Autostart"),    "-", RG_DIALOG_FLAG_NORMAL, &start_with_board_cb},
        RG_DIALOG_SEPARATOR,
        {0, _("Reset settings"), NULL, RG_DIALOG_FLAG_NORMAL, &reset_cb},
        RG_DIALOG_END,
    };
    rg_gui_dialog(option->label, options, 0);
    return RG_DIALOG_REDRAW;
}

static rg_gui_event_t open_video(rg_gui_option_t *option, rg_gui_event_t event)
{
    if (event != RG_DIALOG_ENTER)
        return RG_DIALOG_VOID;
    const rg_gui_option_t options[] = {
        {0, _("Start screen"), "-", RG_DIALOG_FLAG_NORMAL, &start_screen_cb},
        {0, _("Hide screens"), "-", RG_DIALOG_FLAG_NORMAL, &toggle_tabs_cb},
        {0, _("Show covers"),  "-", RG_DIALOG_FLAG_NORMAL, &show_covers_cb},
        {0, _("Scroll mode"),  "-", RG_DIALOG_FLAG_NORMAL, &scroll_mode_cb},
        RG_DIALOG_END,
    };
    rg_gui_dialog(option->label, options, 0);
    return RG_DIALOG_REDRAW;
}

// A number from 0 to 100 for all programs, in steps of 5; `heard` sets the music's.
static rg_gui_event_t percent(rg_gui_option_t *option, rg_gui_event_t event, const char *key,
                              int otherwise, const char *none, void (*heard)(int))
{
    int value = rg_settings_get_number(NS_GLOBAL, key, otherwise);
    if (value < 0 || value > 100)
        value = otherwise;
    if (event == RG_DIALOG_PREV || event == RG_DIALOG_NEXT)
    {
        value += event == RG_DIALOG_NEXT ? 5 : -5;
        value = RG_MIN(RG_MAX(value, 0), 100);
        rg_settings_set_number(NS_GLOBAL, key, value);
        heard(value);
        return RG_DIALOG_REDRAW;
    }
    if (value)
        sprintf(option->value, "%d%%", value);
    else
        strcpy(option->value, none);
    return RG_DIALOG_VOID;
}

// For the music and every emulator, each of which reads it for itself as it starts.
static rg_gui_event_t volume_cb(rg_gui_option_t *option, rg_gui_event_t event)
{
    return percent(option, event, VOLUME_KEY, VOLUME_DEFAULT, _("Mute"), &music_volume);
}

// The speaker's own level, on top of it. TinyNES's core has none.
static rg_gui_event_t speaker_cb(rg_gui_option_t *option, rg_gui_event_t event)
{
    return percent(option, event, SPEAKER_KEY, SPEAKER_DEFAULT, _("Off"), &music_speaker);
}

static rg_gui_event_t open_audio(rg_gui_option_t *option, rg_gui_event_t event)
{
    if (event != RG_DIALOG_ENTER)
        return RG_DIALOG_VOID;
    const rg_gui_option_t options[] = {
        {0, _("Volume"), "-", RG_DIALOG_FLAG_NORMAL, &volume_cb},
        {0, _("Speaker"), "-", RG_DIALOG_FLAG_NORMAL, &speaker_cb},
        {0, _("Music"),  "-", RG_DIALOG_FLAG_NORMAL, &music_cb},
        {0, _("About the music"), NULL, RG_DIALOG_FLAG_NORMAL, &music_about_cb},
        RG_DIALOG_END,
    };
    rg_gui_dialog(option->label, options, 0);
    return RG_DIALOG_REDRAW;
}

// What `nes` reads for each game; what is as TinyNES has it is not written.
#define NES "nes"

static int nes_chosen(const char *key, const char *const *names, int count, int otherwise)
{
    char *name = rg_settings_get_string(NES, key, NULL);
    const int chosen = nes_find(names, count, name, otherwise);
    free(name);
    return chosen;
}

// One of a list: with left and right, or from a menu of them.
static rg_gui_event_t choose(rg_gui_option_t *option, rg_gui_event_t event, const char *key,
                             const char *const *names, int count, int otherwise)
{
    int chosen = nes_chosen(key, names, count, otherwise);
    if (event == RG_DIALOG_PREV || event == RG_DIALOG_NEXT)
        chosen = (chosen + (event == RG_DIALOG_NEXT ? 1 : count - 1)) % count;
    if (event == RG_DIALOG_ENTER)
    {
        rg_gui_option_t options[count + 1];
        for (int i = 0; i < count; i++)
            options[i] = (rg_gui_option_t){i, names[i], NULL, RG_DIALOG_FLAG_NORMAL, NULL};
        options[count] = (rg_gui_option_t)RG_DIALOG_END;
        const int picked = rg_gui_dialog(option->label, options, chosen);
        if (picked != RG_DIALOG_CANCELLED)
            chosen = picked;
    }
    if (event == RG_DIALOG_PREV || event == RG_DIALOG_NEXT || event == RG_DIALOG_ENTER)
    {
        rg_settings_set_string(NES, key, names[chosen]);
        return RG_DIALOG_REDRAW;
    }
    strcpy(option->value, names[chosen]);
    return RG_DIALOG_VOID;
}

static rg_gui_event_t shape_cb(rg_gui_option_t *option, rg_gui_event_t event)
{
    return choose(option, event, "Shape", nes_shapes, NES_SHAPES, nes_defaults[NES_SHAPE]);
}

static rg_gui_event_t palette_cb(rg_gui_option_t *option, rg_gui_event_t event)
{
    return choose(option, event, "Palette", nes_palettes, NES_PALETTES, nes_defaults[NES_PALETTE]);
}

// A button's arg is its place in the player's settings.
static const char *button_key(int place)
{
    static char key[16];
    snprintf(key, sizeof(key), "Pad%d.%s", place / NES_BUTTONS + 1, nes_buttons[place % NES_BUTTONS]);
    return key;
}

static int button_chosen(int place)
{
    return nes_chosen(button_key(place), nes_pad_buttons, NES_PAD_BUTTONS, nes_defaults[place]);
}

// The one that had the button picked gets this one's, so that none is without.
static rg_gui_event_t button_cb(rg_gui_option_t *option, rg_gui_event_t event)
{
    const int place = option->arg, first = place - place % NES_BUTTONS, had = button_chosen(place);
    if (event == RG_DIALOG_ENTER)
    {
        rg_gui_option_t options[NES_PAD_BUTTONS + 1];
        for (int i = 0; i < NES_PAD_BUTTONS; i++)
            options[i] = (rg_gui_option_t){i, nes_pad_buttons[i], NULL, RG_DIALOG_FLAG_NORMAL, NULL};
        options[NES_PAD_BUTTONS] = (rg_gui_option_t)RG_DIALOG_END;
        const int picked = rg_gui_dialog(option->label, options, had);
        if (picked != RG_DIALOG_CANCELLED && picked != had)
        {
            for (int other = first; other < first + NES_BUTTONS; other++)
                if (button_chosen(other) == picked)
                    rg_settings_set_string(NES, button_key(other), nes_pad_buttons[had]);
            rg_settings_set_string(NES, button_key(place), nes_pad_buttons[picked]);
        }
        return RG_DIALOG_REDRAW;
    }
    strcpy(option->value, nes_pad_buttons[had]);
    return RG_DIALOG_VOID;
}

static rg_gui_event_t button_defaults_cb(rg_gui_option_t *option, rg_gui_event_t event)
{
    if (event != RG_DIALOG_ENTER)
        return RG_DIALOG_VOID;
    for (int place = option->arg; place < option->arg + NES_BUTTONS; place++)
        rg_settings_delete(NES, button_key(place));
    return RG_DIALOG_REDRAW;
}

static rg_gui_event_t open_buttons(rg_gui_option_t *option, rg_gui_event_t event)
{
    if (event != RG_DIALOG_ENTER)
        return RG_DIALOG_VOID;
    rg_gui_option_t options[NES_BUTTONS + 3];
    for (int i = 0; i < NES_BUTTONS; i++)
        options[i] = (rg_gui_option_t){option->arg + i, nes_buttons[i], "-", RG_DIALOG_FLAG_NORMAL, &button_cb};
    options[NES_BUTTONS] = (rg_gui_option_t)RG_DIALOG_SEPARATOR;
    options[NES_BUTTONS + 1] = (rg_gui_option_t){option->arg, _("Defaults"), NULL, RG_DIALOG_FLAG_NORMAL, &button_defaults_cb};
    options[NES_BUTTONS + 2] = (rg_gui_option_t)RG_DIALOG_END;
    rg_gui_dialog(option->label, options, 0);
    return RG_DIALOG_REDRAW;
}

static rg_gui_event_t open_nes(rg_gui_option_t *option, rg_gui_event_t event)
{
    if (event != RG_DIALOG_ENTER)
        return RG_DIALOG_VOID;
    const rg_gui_option_t options[] = {
        {0, _("Aspect ratio"),      "-", RG_DIALOG_FLAG_NORMAL, &shape_cb},
        {0, _("Palette"),           "-", RG_DIALOG_FLAG_NORMAL, &palette_cb},
        {0, _("Player 1 buttons"), NULL, RG_DIALOG_FLAG_NORMAL, &open_buttons},
        {NES_BUTTONS, _("Player 2 buttons"), NULL, RG_DIALOG_FLAG_NORMAL, &open_buttons},
        RG_DIALOG_END,
    };
    rg_gui_dialog(option->label, options, 0);
    return RG_DIALOG_REDRAW;
}

// The others have nothing so far, and a menu does not work without an entry.
static rg_gui_event_t open_menu(rg_gui_option_t *option, rg_gui_event_t event)
{
    if (event != RG_DIALOG_ENTER)
        return RG_DIALOG_VOID;
    const rg_gui_option_t options[] = {{0, _("Nothing here yet"), NULL, RG_DIALOG_FLAG_DISABLED, NULL}, RG_DIALOG_END};
    rg_gui_dialog(option->label, options, 0);
    return RG_DIALOG_REDRAW;
}

void settings_menu(void)
{
    const rg_gui_option_t options[] = {
        {0, _("General"), NULL, RG_DIALOG_FLAG_NORMAL, &open_general},
        {0, _("Video"),   NULL, RG_DIALOG_FLAG_NORMAL, &open_video},
        {0, _("Audio"),   NULL, RG_DIALOG_FLAG_NORMAL, &open_audio},
        {0, _("Input"),   NULL, RG_DIALOG_FLAG_NORMAL, &open_menu},
        {0, _("NES"),     NULL, RG_DIALOG_FLAG_NORMAL, &open_nes},
        {0, _("SNES"),    NULL, RG_DIALOG_FLAG_NORMAL, &open_menu},
        {0, _("GBC"),     NULL, RG_DIALOG_FLAG_NORMAL, &open_menu},
        {0, _("GBA"),     NULL, RG_DIALOG_FLAG_NORMAL, &open_menu},
        {0, _("Exult"),   NULL, RG_DIALOG_FLAG_NORMAL, &open_menu},
        {0, _("VCMI"),    NULL, RG_DIALOG_FLAG_NORMAL, &open_menu},
        RG_DIALOG_SEPARATOR,
        {0, _("Quit"),    NULL, RG_DIALOG_FLAG_NORMAL, &quit_cb},
        RG_DIALOG_END,
    };
    rg_gui_dialog(_("Settings"), options, 0);
}
