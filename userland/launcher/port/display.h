// SPDX-License-Identifier: GPL-2.0-only
// The screen, /dev/fb, for rg_display.c. What retro-go draws goes into a copy
// in memory, and what that changed goes to the screen at twice the size when
// the launcher next waits or looks at the pads: a dialog of thirty rectangles
// is one frame. The screen has two pages, each of which is behind by its own
// changes.
#include <espresso.h>
#include <errno.h>

static struct screen lcd = { .fd = -1 };
static uint16_t lcd_pixels[RG_SCREEN_HEIGHT][RG_SCREEN_WIDTH];
static struct { int16_t from, to; } lcd_behind[2][RG_SCREEN_HEIGHT];
static int lcd_back;
static bool lcd_changed;
static struct { int left, top, width, height, at; } lcd_window;
static uint16_t lcd_buffer[LCD_BUFFER_LENGTH];

static void lcd_mark(int y, int from, int to)
{
    for (int page = 0; page < 2; page++)
    {
        lcd_behind[page][y].from = RG_MIN(lcd_behind[page][y].from, from);
        lcd_behind[page][y].to = RG_MAX(lcd_behind[page][y].to, to);
    }
    lcd_changed = true;
}

static void lcd_init(void)
{
    if (!screen_open(&lcd))
    {
        printf("launcher: the screen: %s\n", strerror(errno));
        exit(1);
    }
    RG_ASSERT(lcd.width == RG_SCREEN_WIDTH * 2 && lcd.height == RG_SCREEN_HEIGHT * 2, "not the screen's size");
    for (int y = 0; y < RG_SCREEN_HEIGHT; y++)
        lcd_mark(y, 0, RG_SCREEN_WIDTH);
}

static void lcd_deinit(void)
{
    screen_close(&lcd);
}

static void lcd_set_backlight(float percent)
{
}

// Two pixels at a time: most of a redrawn picture is as it was.
static void lcd_put(int x, int y, const uint16_t *from, int width)
{
    uint16_t *to = &lcd_pixels[y][x];
    int first = 0, last = width;
    if (!(((uintptr_t)to | (uintptr_t)from) & 3))
        while (first + 2 <= width && *(const uint32_t *)(to + first) == *(const uint32_t *)(from + first))
            first += 2;
    while (first < width && to[first] == from[first])
        first++;
    if (first == width)
        return;
    while (to[last - 1] == from[last - 1])
        last--;
    memcpy(to + first, from + first, (last - first) * 2);
    lcd_mark(y, x + first, x + last);
}

// A picture as large as the screen.
static void lcd_draw(const rg_surface_t *picture)
{
    RG_ASSERT(picture->width == RG_SCREEN_WIDTH && picture->height == RG_SCREEN_HEIGHT &&
              picture->format == RG_PIXEL_565_LE, "not a picture of the screen's size");
    for (int y = 0; y < RG_SCREEN_HEIGHT; y++)
        lcd_put(0, y, picture->data + picture->offset + y * picture->stride, RG_SCREEN_WIDTH);
}

static void lcd_set_window(int left, int top, int width, int height)
{
    lcd_window.left = left;
    lcd_window.top = top;
    lcd_window.width = width;
    lcd_window.height = height;
    lcd_window.at = 0;
}

static inline uint16_t *lcd_get_buffer(size_t length)
{
    return lcd_buffer;
}

// Whole lines, but from rg_display_clear_rect; high byte first.
static inline void lcd_send_buffer(uint16_t *buffer, size_t length)
{
    for (size_t i = 0; i < length; i++)
        buffer[i] = buffer[i] << 8 | buffer[i] >> 8;
    while (length > 0)
    {
        int x = lcd_window.at % lcd_window.width, y = lcd_window.top + lcd_window.at / lcd_window.width;
        int count = RG_MIN(lcd_window.width - x, (int)length);
        int from = RG_MAX(lcd_window.left + x, 0), to = RG_MIN(lcd_window.left + x + count, RG_SCREEN_WIDTH);
        if (y >= 0 && y < RG_SCREEN_HEIGHT && from < to)
            lcd_put(from, y, buffer + from - lcd_window.left - x, to - from);
        buffer += count;
        length -= count;
        lcd_window.at += count;
    }
}

static void lcd_sync(void)
{
}

void rg_display_flush(void)
{
    if (!lcd_changed || lcd.fd < 0)
        return;
    for (int y = 0; y < RG_SCREEN_HEIGHT; y++)
    {
        const int from = lcd_behind[lcd_back][y].from, to = lcd_behind[lcd_back][y].to;
        if (from >= to)
            continue;
        uint32_t line[RG_SCREEN_WIDTH * 2], *out = line;
        for (int x = from; x < to; x++)
        {
            const uint32_t p = lcd_pixels[y][x];
            const uint32_t rgb = (p & 0xf800) << 8 | (p & 0xe000) << 3 | (p & 0x07e0) << 5 | (p & 0x0600) >> 1 |
                                 (p & 0x001f) << 3 | (p & 0x001c) >> 2;
            *out++ = rgb;
            *out++ = rgb;
        }
        uint32_t *at = lcd.page + y * 2 * lcd.width + from * 2;
        memcpy(at, line, (out - line) * 4);
        memcpy(at + lcd.width, line, (out - line) * 4);
        lcd_behind[lcd_back][y].from = RG_SCREEN_WIDTH;
        lcd_behind[lcd_back][y].to = 0;
    }
    if (screen_show(&lcd))
        lcd_back = !lcd_back;
    lcd_changed = false;
}

void rg_display_lend(void)
{
    rg_display_flush();
    lcd_deinit();
}

void rg_display_lend_black(void)
{
    screen_leave_black(&lcd);
}

void rg_display_take_back(void)
{
    lcd_init();
}
