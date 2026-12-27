// SPDX-License-Identifier: GPL-2.0-or-later
// A system's games, in the frame that pixel.py makes: the logo, which is in the
// frame's picture, over them, and the cover and what is known of the game on
// the right. The bar at the bottom has the keys and the clock.
#include <rg_system.h>
#include <stdio.h>
#include <string.h>
#include "applications.h"
#include "gui.h"

#define LINE 14                 // a letter's 10, one over and under it, and two between
#define GAMES_LEFT 20
#define GAMES_TOP 93            // 16 lines, in the middle of the dark part, 90 to 320
#define GAMES_WIDTH 310
#define GAMES_BOTTOM 317
#define COVER_LEFT 350          // the panel's inside
#define COVER_TOP 10
#define COVER_WIDTH 280
#define COVER_HEIGHT 220
#define COVER_CUT 16            // a cover this much too high is cut, not made smaller
#define ABOUT_LEFT 370
#define ABOUT_TOP 256
#define BAR_TOP 344

rg_color_t pixel_colour(const char *name); // port/pixel.c
bool pixel_logo(const char *name);

int list_lines(const tab_t *tab)
{
    return (GAMES_BOTTOM - GAMES_TOP) / LINE - (tab->navpath ? 1 : 0);
}

// Where the game's battery save or save state is; false if it has none.
bool list_saved(const void *of, int kind, char *path, size_t size)
{
    static const char *const kept[] = {"media/saves/%s/%.*s.sav", "media/states/%s/%.*s.state"}; // userland/c/game.h
    const retro_file_t *file = of;
    const char *end = strrchr(file->name, '.');
    int length = end ? end - file->name : strlen(file->name);
    size_t root = snprintf(path, size, RG_STORAGE_ROOT "/");
    return snprintf(path + root, size - root, kept[kind], file->app->short_name, length, file->name) < size - root &&
           rg_storage_exists(path);
}

// What takes the card to know, read once for the game that is chosen.
void list_look(tab_t *tab, const void *of)
{
    const retro_file_t *file = of;
    char path[RG_PATH_MAX + 1];

    tab->about = NULL;
    if (!file || file->type != RETRO_TYPE_FILE || !file->app)
        return;
    snprintf(path, sizeof(path), "%s/%s", file->folder, file->name);
    tab->about_size = rg_storage_stat(path).size;
    tab->about_saved = list_saved(file, SAVED_BATTERY, path, sizeof(path)) || list_saved(file, SAVED_STATE, path, sizeof(path));
    tab->about = file;
}

static void draw_games(const tab_t *tab)
{
    const listbox_t *list = &tab->listbox;
    int lines = list_lines(tab), top = GAMES_TOP, first;

    if (tab->navpath)
    {
        char folder[64];
        snprintf(folder, sizeof(folder), "[%s]", rg_basename(tab->navpath));
        rg_gui_draw_text(GAMES_LEFT + 5, top + 1, GAMES_WIDTH - 10, folder, C_WHITE, C_TRANSPARENT, 0);
        top += LINE;
    }

    if (gui.scroll_mode == SCROLL_MODE_PAGING)
        first = list->cursor / lines * lines;
    else // The chosen one in the middle, but no space over the first or under the last
        first = RG_MAX(0, RG_MIN(list->cursor - lines / 2, list->length - lines));

    for (int i = first; i < first + lines && i < list->length; i++, top += LINE)
    {
        bool chosen = i == list->cursor && list->items[i].arg;
        if (chosen)
            rg_gui_draw_rect(GAMES_LEFT, top, GAMES_WIDTH, LINE, 0, 0, pixel_colour(tab->name));
        rg_gui_draw_text(GAMES_LEFT + 5, top + 1, GAMES_WIDTH - 10, list->items[i].text,
                         chosen ? C_WHITE : C_SILVER, C_TRANSPARENT, 0);
    }
}

static void draw_cover(const rg_image_t *cover)
{
    int width = cover->width, height = cover->height;

    if (width <= COVER_WIDTH && height <= COVER_HEIGHT + COVER_CUT)
    {
        int shown = RG_MIN(height, COVER_HEIGHT - 4);
        rg_gui_copy_buffer(COVER_LEFT + (COVER_WIDTH - width) / 2, COVER_TOP + (COVER_HEIGHT - shown) / 2, width, shown,
                           cover->stride, (const void *)((const char *)cover->data + (height - shown) / 2 * cover->stride), false);
        return;
    }
    if (width * COVER_HEIGHT > height * COVER_WIDTH)
    {
        height = RG_MAX(1, height * COVER_WIDTH / width);
        width = COVER_WIDTH;
    }
    else
    {
        width = RG_MAX(1, width * COVER_HEIGHT / height);
        height = COVER_HEIGHT;
    }
    rg_gui_draw_image(COVER_LEFT + (COVER_WIDTH - width) / 2, COVER_TOP + (COVER_HEIGHT - height) / 2, width, height, true, cover);
}

static void draw_about(tab_t *tab)
{
    const listbox_item_t *item = gui_get_selected_item(tab);
    char text[5][40] = {0};
    int count = 0;

    if (tab->status[1].left[0]) // Loading...
        snprintf(text[count++], sizeof(*text), "%s", tab->status[1].left);
    else if (item && item->arg)
        snprintf(text[count++], sizeof(*text), "Game    %d of %d", tab->listbox.cursor + 1, tab->listbox.length);
    if (item && item->arg && tab->about == item->arg)
    {
        unsigned size = tab->about_size;
        if (size < 1000 << 10)
            snprintf(text[count++], sizeof(*text), "Size    %u KB", (size + 512) >> 10);
        else
            snprintf(text[count++], sizeof(*text), "Size    %u.%u MB", size >> 20, (size >> 10) % 1024 * 10 / 1024);
        snprintf(text[count++], sizeof(*text), "Saved   %s", tab->about_saved ? "yes" : "no");
    }
    if (tab->status[1].right[0]) // CRC32..., No cover
        snprintf(text[count++], sizeof(*text), "%s", tab->status[1].right);
    for (int i = 0; i < count; i++)
        rg_gui_draw_text(ABOUT_LEFT, ABOUT_TOP + i * LINE, 0, text[i], C_SILVER, C_TRANSPARENT, 0);
}

void list_draw(tab_t *tab)
{
    if (!pixel_logo(tab->name) && !tab->banner)
        tab->banner = gui_get_image("banner", tab->name);
    if (!pixel_logo(tab->name) && tab->banner)
        rg_gui_draw_image(10 + (330 - tab->banner->width) / 2, 10 + (60 - tab->banner->height) / 2, 0, 0, false, tab->banner);
    draw_games(tab);
    if (tab->preview)
        draw_cover(tab->preview);
    draw_about(tab);
    rg_gui_draw_text(13, BAR_TOP, 0, "A Select   B Back   HOME Settings", C_WHITE, C_TRANSPARENT, 0);
    rg_gui_draw_icons_at(BAR_TOP, C_WHITE);
}
