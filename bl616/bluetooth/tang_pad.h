// TinyTang — the controller as the desktop's pointer.
//
// The pad is read by the core and relayed here as the joypad word; this turns
// it into the input the desktop already understands -- xterm SGR mouse reports
// -- so nothing in tinydesk has to know a controller exists.  The desktop
// enables mouse reporting itself and parses exactly this form, so the whole
// interface is the one it already speaks.
//
// Bit assignments are not guessable and are pinned here: the core relays the
// SNES/NES pad word in the shift order the controller sends, MSB last, so
//
//     bit 4  up      bit 8  A        (A and B are what the core's own menu
//     bit 5  down    bit 0  B         uses as "choose"; PROT-006)
//     bit 6  left    bit 10 L / LB
//     bit 7  right
//
// The word's own comment calls bits 6 and 7 LT and RT, which is DS2 naming:
// on a SNES pad those are the D-pad's left and right, and the core's NES
// mapping (`{joy1[7:2], ...}`) depends on exactly that.  Confirmed against
// src/controller_snes.v's shift table.
//
// A Bluetooth mouse drives the same pointer (tang_pad_pointer): its movement
// is scaled from counts to cells and its buttons merge with A and B.
//
// Coordinates are cells and one-based on the wire: the desktop subtracts one
// when it parses, so a pointer at cell (0,0) is reported as (1,1).

#ifndef TANG_PAD_H
#define TANG_PAD_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

/* The pad word, as the core relays it. */
#define TANG_PAD_UP    0x010u
#define TANG_PAD_DOWN  0x020u
#define TANG_PAD_LEFT  0x040u
#define TANG_PAD_RIGHT 0x080u
#define TANG_PAD_A     0x100u
#define TANG_PAD_B     0x001u
#define TANG_PAD_LB    0x400u

/* The rest of the word, for a pad the BL616 sends to the core (command 0x09,
 * FPGA_CMD_JOYSTICK): the SNES order the core's own pads use, bit 0 B to bit
 * 11 R -- (R L X A RT LT DN UP START SELECT Y B) in iosys_bl616.v's naming,
 * RT and LT being right and left -- and HOME in bit 12, past the SNES pad's
 * twelve bits, so a core that keeps only those never sees it.  L is LB. */
#define TANG_PAD_Y      0x002u
#define TANG_PAD_SELECT 0x004u
#define TANG_PAD_START  0x008u
#define TANG_PAD_X      0x200u
#define TANG_PAD_RB     0x800u
#define TANG_PAD_HOME   0x1000u

/* A mouse, as the pointer sees it: movement, wheel and presses gathered
 * since the last step, and the buttons as they are now.  HID boot mouse
 * buttons: bit 0 left, bit 1 right, bit 2 middle. */
typedef struct {
    uint8_t buttons;
    uint8_t pressed;          /* buttons pressed since the last step */
    int     dx, dy;           /* counts; +x right, +y down */
    int     wheel;            /* detents; + is away from the user (scroll up) */
} tang_mouse_t;

#define TANG_MOUSE_LEFT   0x01u
#define TANG_MOUSE_RIGHT  0x02u
#define TANG_MOUSE_MIDDLE 0x04u

/* Add one HID boot mouse report -- buttons, then X and Y as signed bytes,
 * then optionally a signed wheel byte -- to `m`.  Movement and wheel
 * accumulate; the buttons are replaced.  A report shorter than three bytes is
 * ignored. */
void tang_mouse_boot_add(tang_mouse_t *m, const uint8_t *report, size_t len);

#endif /* TANG_PAD_H */
