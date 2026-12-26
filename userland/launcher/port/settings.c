// SPDX-License-Identifier: GPL-2.0-only
// Global Settings, the menu on X: what is the same for every system.
#include <rg_system.h>

void global_settings(void)
{
    const rg_gui_option_t options[] = {
        {0, _("Back"), NULL, RG_DIALOG_FLAG_NORMAL, NULL},
        RG_DIALOG_END,
    };
    rg_gui_dialog(_("Global Settings"), options, 0);
}
