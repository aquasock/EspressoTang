// SPDX-License-Identifier: GPL-2.0-only
// Settings, the menu on HOME, and the menus in it. B and HOME close them.
#include <rg_system.h>
#include "music.h"
#include "gbc_settings.h"
#include "nes_settings.h"
#include "snes_settings.h"
#include "n64_settings.h"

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

// For the music and every emulator, each of which reads it for itself as it starts.
static rg_gui_event_t volume_cb(rg_gui_option_t *option, rg_gui_event_t event)
{
    int volume = rg_settings_get_number(NS_GLOBAL, VOLUME_KEY, VOLUME_DEFAULT);
    if (volume < 0 || volume > 100)
        volume = VOLUME_DEFAULT;
    if (event == RG_DIALOG_PREV || event == RG_DIALOG_NEXT)
    {
        volume += event == RG_DIALOG_NEXT ? 5 : -5;
        volume = RG_MIN(RG_MAX(volume, 0), 100);
        rg_settings_set_number(NS_GLOBAL, VOLUME_KEY, volume);
        music_volume(volume);
        return RG_DIALOG_REDRAW;
    }
    if (volume)
        sprintf(option->value, "%d%%", volume);
    else
        strcpy(option->value, _("Mute"));
    return RG_DIALOG_VOID;
}

static rg_gui_event_t open_audio(rg_gui_option_t *option, rg_gui_event_t event)
{
    if (event != RG_DIALOG_ENTER)
        return RG_DIALOG_VOID;
    const rg_gui_option_t options[] = {
        {0, _("Volume"), "-", RG_DIALOG_FLAG_NORMAL, &volume_cb},
        {0, _("Music"),  "-", RG_DIALOG_FLAG_NORMAL, &music_cb},
        {0, _("About the music"), NULL, RG_DIALOG_FLAG_NORMAL, &music_about_cb},
        RG_DIALOG_END,
    };
    rg_gui_dialog(option->label, options, 0);
    return RG_DIALOG_REDRAW;
}

// What `nes`, `gbc`, `snes` and `n64` read for each game; what is as the player has it is not written.
#define NES "nes"
#define GBC "gbc" // and the Game Boy's
#define SNES "snes"
#define N64 "n64"

static int chosen_of(const char *file, const char *key, const char *const *names, int count, int otherwise)
{
    char *name = rg_settings_get_string(file, key, NULL);
    const int chosen = settings_find(names, count, name, otherwise);
    free(name);
    return chosen;
}

// One of a list: with left and right, or from a menu of them.
static rg_gui_event_t choose(rg_gui_option_t *option, rg_gui_event_t event, const char *file, const char *key,
                             const char *const *names, int count, int otherwise)
{
    int chosen = chosen_of(file, key, names, count, otherwise);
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
        rg_settings_set_string(file, key, names[chosen]);
        return RG_DIALOG_REDRAW;
    }
    strcpy(option->value, names[chosen]);
    return RG_DIALOG_VOID;
}

static rg_gui_event_t shape_cb(rg_gui_option_t *option, rg_gui_event_t event)
{
    return choose(option, event, NES, "Shape", nes_shapes, NES_SHAPES, nes_defaults[NES_SHAPE]);
}

static rg_gui_event_t palette_cb(rg_gui_option_t *option, rg_gui_event_t event)
{
    return choose(option, event, NES, "Palette", nes_palettes, NES_PALETTES, nes_defaults[NES_PALETTE]);
}

static rg_gui_event_t gb_palette_cb(rg_gui_option_t *option, rg_gui_event_t event)
{
    return choose(option, event, GBC, "Palette", gbc_palettes, GBC_PALETTES, gbc_defaults[GBC_PALETTE]);
}

static rg_gui_event_t gbc_colours_cb(rg_gui_option_t *option, rg_gui_event_t event)
{
    return choose(option, event, GBC, "Colours", gbc_colours, GBC_COLOURS, gbc_defaults[GBC_COLOUR]);
}

static rg_gui_event_t snes_shape_cb(rg_gui_option_t *option, rg_gui_event_t event)
{
    return choose(option, event, SNES, "Shape", snes_shapes, SNES_SHAPES, snes_defaults[SNES_SHAPE]);
}

static rg_gui_event_t snes_lines_cb(rg_gui_option_t *option, rg_gui_event_t event)
{
    return choose(option, event, SNES, "Lines", snes_lines, 2, snes_defaults[SNES_LINES]);
}

// The buttons of a player of a system: which one of the pad each is. An option's arg is
// 16 times the place here, and the button.
#define BUTTONS 16
static const struct
{
    const char *file, *key; // which the button's name follows
    const char *const *names, *const *pad;
    int count, pad_count;
    const uint8_t *defaults;
} players[] = {
    {NES, "Pad1.", nes_buttons, nes_pad_buttons, NES_BUTTONS, NES_PAD_BUTTONS, nes_defaults},
    {NES, "Pad2.", nes_buttons, nes_pad_buttons, NES_BUTTONS, NES_PAD_BUTTONS, nes_defaults + NES_BUTTONS},
    {GBC, "Pad.", gbc_buttons, gbc_pad_buttons, GBC_BUTTONS, GBC_PAD_BUTTONS, gbc_defaults + GBC_MAP},
    {SNES, "Pad.", snes_buttons, snes_pad_buttons, SNES_BUTTONS, SNES_BUTTONS, snes_defaults + SNES_PAD},
    {N64, "Pad.", n64_buttons, n64_pad_buttons, N64_BUTTONS, N64_PAD_BUTTONS, n64_defaults},
};

static const char *button_key(int place)
{
    static char key[16];
    snprintf(key, sizeof(key), "%s%s", players[place / BUTTONS].key, players[place / BUTTONS].names[place % BUTTONS]);
    return key;
}

static int button_chosen(int place)
{
    const typeof(players[0]) *player = &players[place / BUTTONS];
    return chosen_of(player->file, button_key(place), player->pad, player->pad_count, player->defaults[place % BUTTONS]);
}

// The one that had the button picked gets this one's, so that none is without.
static rg_gui_event_t button_cb(rg_gui_option_t *option, rg_gui_event_t event)
{
    const int place = option->arg, first = place - place % BUTTONS, had = button_chosen(place);
    const typeof(players[0]) *player = &players[place / BUTTONS];
    if (event == RG_DIALOG_ENTER)
    {
        rg_gui_option_t options[player->pad_count + 1];
        for (int i = 0; i < player->pad_count; i++)
            options[i] = (rg_gui_option_t){i, player->pad[i], NULL, RG_DIALOG_FLAG_NORMAL, NULL};
        options[player->pad_count] = (rg_gui_option_t)RG_DIALOG_END;
        const int picked = rg_gui_dialog(option->label, options, had);
        if (picked != RG_DIALOG_CANCELLED && picked != had)
        {
            for (int other = first; other < first + player->count; other++)
                if (button_chosen(other) == picked)
                    rg_settings_set_string(player->file, button_key(other), player->pad[had]);
            rg_settings_set_string(player->file, button_key(place), player->pad[picked]);
        }
        return RG_DIALOG_REDRAW;
    }
    strcpy(option->value, player->pad[had]);
    return RG_DIALOG_VOID;
}

static rg_gui_event_t button_defaults_cb(rg_gui_option_t *option, rg_gui_event_t event)
{
    if (event != RG_DIALOG_ENTER)
        return RG_DIALOG_VOID;
    for (int place = option->arg; place < option->arg + players[option->arg / BUTTONS].count; place++)
        rg_settings_delete(players[place / BUTTONS].file, button_key(place));
    return RG_DIALOG_REDRAW;
}

// Its arg is the player's place.
static rg_gui_event_t open_buttons(rg_gui_option_t *option, rg_gui_event_t event)
{
    if (event != RG_DIALOG_ENTER)
        return RG_DIALOG_VOID;
    const int first = option->arg * BUTTONS, count = players[option->arg].count;
    rg_gui_option_t options[BUTTONS + 3];
    for (int i = 0; i < count; i++)
        options[i] = (rg_gui_option_t){first + i, players[option->arg].names[i], "-", RG_DIALOG_FLAG_NORMAL, &button_cb};
    options[count] = (rg_gui_option_t)RG_DIALOG_SEPARATOR;
    options[count + 1] = (rg_gui_option_t){first, _("Defaults"), NULL, RG_DIALOG_FLAG_NORMAL, &button_defaults_cb};
    options[count + 2] = (rg_gui_option_t)RG_DIALOG_END;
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
        {1, _("Player 2 buttons"), NULL, RG_DIALOG_FLAG_NORMAL, &open_buttons},
        RG_DIALOG_END,
    };
    rg_gui_dialog(option->label, options, 0);
    return RG_DIALOG_REDRAW;
}

static rg_gui_event_t open_gbc(rg_gui_option_t *option, rg_gui_event_t event)
{
    if (event != RG_DIALOG_ENTER)
        return RG_DIALOG_VOID;
    const rg_gui_option_t options[] = {
        {0, _("Game Boy palette"), "-", RG_DIALOG_FLAG_NORMAL, &gb_palette_cb},
        {0, _("Color correction"), "-", RG_DIALOG_FLAG_NORMAL, &gbc_colours_cb},
        {2, _("Buttons"),         NULL, RG_DIALOG_FLAG_NORMAL, &open_buttons},
        RG_DIALOG_END,
    };
    rg_gui_dialog(option->label, options, 0);
    return RG_DIALOG_REDRAW;
}

static rg_gui_event_t open_snes(rg_gui_option_t *option, rg_gui_event_t event)
{
    if (event != RG_DIALOG_ENTER)
        return RG_DIALOG_VOID;
    const rg_gui_option_t options[] = {
        {0, _("Aspect ratio"), "-", RG_DIALOG_FLAG_NORMAL, &snes_shape_cb},
        {0, _("Extra lines"),  "-", RG_DIALOG_FLAG_NORMAL, &snes_lines_cb},
        {3, _("Buttons"),     NULL, RG_DIALOG_FLAG_NORMAL, &open_buttons},
        RG_DIALOG_END,
    };
    rg_gui_dialog(option->label, options, 0);
    return RG_DIALOG_REDRAW;
}

static rg_gui_event_t open_n64(rg_gui_option_t *option, rg_gui_event_t event)
{
    if (event != RG_DIALOG_ENTER)
        return RG_DIALOG_VOID;
    const rg_gui_option_t options[] = {{4, _("Buttons"), NULL, RG_DIALOG_FLAG_NORMAL, &open_buttons}, RG_DIALOG_END};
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
        {0, _("SNES"),    NULL, RG_DIALOG_FLAG_NORMAL, &open_snes},
        {0, _("N64"),     NULL, RG_DIALOG_FLAG_NORMAL, &open_n64},
        {0, _("GBC"),     NULL, RG_DIALOG_FLAG_NORMAL, &open_gbc},
        {0, _("GBA"),     NULL, RG_DIALOG_FLAG_NORMAL, &open_menu},
        {0, _("Exult"),   NULL, RG_DIALOG_FLAG_NORMAL, &open_menu},
        {0, _("VCMI"),    NULL, RG_DIALOG_FLAG_NORMAL, &open_menu},
        RG_DIALOG_SEPARATOR,
        {0, _("Quit"),    NULL, RG_DIALOG_FLAG_NORMAL, &quit_cb},
        RG_DIALOG_END,
    };
    rg_gui_dialog(_("Settings"), options, 0);
}
