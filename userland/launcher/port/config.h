// SPDX-License-Identifier: GPL-2.0-only
// retro-go's target for EspressoOS on the Tang Console 138K, whose 1280x720
// screen the launcher sees at half that.
#define RG_TARGET_NAME              "EspressoOS"

#define RG_STORAGE_ROOT             "/sd"

#define RG_AUDIO_USE_INT_DAC        0
#define RG_AUDIO_USE_EXT_DAC        0

#define RG_SCREEN_DRIVER            100     // drivers/display/espresso.h
#define RG_SCREEN_BACKLIGHT         0
#define RG_SCREEN_WIDTH             640
#define RG_SCREEN_HEIGHT            360

#define RG_FONT_DEFAULT             RG_FONT_LUMEN_10

// A pad held while the launcher starts must not offer to reset it.
#define RG_RECOVERY_BTN             RG_KEY_NONE
#define RG_TICK_RATE                100
#define RG_TIMEZONE_DEFAULT         "UTC+00:00"
#define RG_LOG_COLORS               0
#define RG_BUILD_RELEASE            1
