// SPDX-License-Identifier: GPL-2.0-only
// Settings, the menu on X, and the menus in it.
#include <rg_system.h>

#define BACK {0, _("Back"), NULL, RG_DIALOG_FLAG_NORMAL, NULL}

// In components/retro-go/rg_gui.c. They keep what is set in global.json.
rg_gui_event_t show_clock_cb(rg_gui_option_t *option, rg_gui_event_t event);
rg_gui_event_t timezone_cb(rg_gui_option_t *option, rg_gui_event_t event);
rg_gui_event_t language_cb(rg_gui_option_t *option, rg_gui_event_t event);
// In launcher/main/main.c, in launcher.json.
rg_gui_event_t start_with_board_cb(rg_gui_option_t *option, rg_gui_event_t event);
rg_gui_event_t start_screen_cb(rg_gui_option_t *option, rg_gui_event_t event);
rg_gui_event_t toggle_tabs_cb(rg_gui_option_t *option, rg_gui_event_t event);

static rg_gui_event_t open_general(rg_gui_option_t *option, rg_gui_event_t event)
{
    if (event != RG_DIALOG_ENTER)
        return RG_DIALOG_VOID;
    const rg_gui_option_t options[] = {
        {0, _("Show clock"),           "-", RG_DIALOG_FLAG_NORMAL, &show_clock_cb},
        {0, _("Timezone"),             "-", RG_DIALOG_FLAG_NORMAL, &timezone_cb},
        {0, _("Language"),             "-", RG_DIALOG_FLAG_NORMAL, &language_cb},
        {0, _("Start with the board"), "-", RG_DIALOG_FLAG_NORMAL, &start_with_board_cb},
        {0, _("Start screen"),         "-", RG_DIALOG_FLAG_NORMAL, &start_screen_cb},
        {0, _("Hide tabs"),            "-", RG_DIALOG_FLAG_NORMAL, &toggle_tabs_cb},
        BACK,
        RG_DIALOG_END,
    };
    rg_gui_dialog(option->label, options, 0);
    return RG_DIALOG_REDRAW;
}

// The others have nothing but Back so far.
static rg_gui_event_t open_menu(rg_gui_option_t *option, rg_gui_event_t event)
{
    if (event != RG_DIALOG_ENTER)
        return RG_DIALOG_VOID;
    const rg_gui_option_t options[] = {BACK, RG_DIALOG_END};
    rg_gui_dialog(option->label, options, 0);
    return RG_DIALOG_REDRAW;
}

void settings_menu(void)
{
    const rg_gui_option_t options[] = {
        {0, _("General"), NULL, RG_DIALOG_FLAG_NORMAL, &open_general},
        {0, _("Video"),   NULL, RG_DIALOG_FLAG_NORMAL, &open_menu},
        {0, _("Audio"),   NULL, RG_DIALOG_FLAG_NORMAL, &open_menu},
        {0, _("Input"),   NULL, RG_DIALOG_FLAG_NORMAL, &open_menu},
        {0, _("NES"),     NULL, RG_DIALOG_FLAG_NORMAL, &open_menu},
        {0, _("SNES"),    NULL, RG_DIALOG_FLAG_NORMAL, &open_menu},
        {0, _("GBC"),     NULL, RG_DIALOG_FLAG_NORMAL, &open_menu},
        {0, _("GBA"),     NULL, RG_DIALOG_FLAG_NORMAL, &open_menu},
        {0, _("Exult"),   NULL, RG_DIALOG_FLAG_NORMAL, &open_menu},
        {0, _("VCMI"),    NULL, RG_DIALOG_FLAG_NORMAL, &open_menu},
        BACK,
        RG_DIALOG_END,
    };
    rg_gui_dialog(_("Settings"), options, 0);
}
