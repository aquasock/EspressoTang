//! Characters into a page of 32-bit pixels.

use super::term::{Cell, COLS, ROWS};
use super::{arrows::SYMBOL, boxes::BOX};
use super::lumen::{FONT, FONT_CELL_H, FONT_CELL_W, FONT_FIRST, FONT_LAST};

pub const WIDTH: usize = 1280;
pub const HEIGHT: usize = 720;
/// Every dot of the font is this many pixels wide and high.
const SCALE: usize = 2;
const CELL_W: usize = FONT_CELL_W * SCALE;
const CELL_H: usize = FONT_CELL_H * SCALE;
const LEFT: usize = (WIDTH - COLS * CELL_W) / 2;
const TOP: usize = (HEIGHT - ROWS * CELL_H) / 2;

const _: () = assert!(COLS * CELL_W <= WIDTH && ROWS * CELL_H <= HEIGHT);

/// Lumen has ASCII; the other tables are drawn to its cell.
fn glyph(ch: u16) -> &'static [u8; FONT_CELL_H] {
    if (FONT_FIRST as u16..=FONT_LAST as u16).contains(&ch) {
        return &FONT[(ch - FONT_FIRST as u16) as usize];
    }
    if ch == 0xa0 {
        return &FONT[0];
    }
    BOX.iter().chain(SYMBOL.iter()).find(|(code, _)| *code == ch)
        .map_or(&FONT[(b'?' - FONT_FIRST) as usize], |(_, rows)| rows)
}

/// 0x00RRGGBB of one of xterm's 256 colours.
pub fn rgb(colour: u8) -> u32 {
    const NAMED: [u32; 16] = [
        0x000000, 0xcd3131, 0x23c552, 0xd7ba2d, 0x3b82f6, 0xc061cb, 0x2bb8c9, 0xd0d0d0,
        0x707070, 0xff6b6b, 0x5af78e, 0xffe066, 0x7ab4ff, 0xe89aef, 0x6fe3f0, 0xffffff,
    ];
    let level = |v: u8| if v == 0 { 0 } else { 55 + 40 * v as u32 };
    match colour {
        0..=15 => NAMED[colour as usize],
        16..=231 => {
            let c = colour - 16;
            level(c / 36) << 16 | level(c / 6 % 6) << 8 | level(c % 6)
        }
        _ => (8 + 10 * (colour as u32 - 232)) * 0x010101,
    }
}

pub fn cell(page: &mut [u32], x: usize, y: usize, cell: Cell) {
    let (fg, bg) = (rgb(cell.fg), rgb(cell.bg));
    let left = LEFT + x * CELL_W;
    let lines = page.chunks_exact_mut(WIDTH).skip(TOP + y * CELL_H).take(CELL_H);
    for (i, line) in lines.enumerate() {
        let mut dots = glyph(cell.ch)[i / SCALE];
        for dot in line[left..left + CELL_W].chunks_exact_mut(SCALE) {
            dot.fill(if dots >> (FONT_CELL_W - 1) & 1 != 0 { fg } else { bg });
            dots <<= 1;
        }
    }
}
