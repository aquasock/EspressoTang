// SPDX-License-Identifier: GPL-3.0-or-later
//! The kernel's screen terminal on the PC, for run.py.
//!
//!     screen-test grid            each length-prefixed case on stdin: its grid
//!     screen-test picture <ppm>   stdin as the board would show it
#![allow(dead_code)]

use std::io::{Read, Write};

#[path = "../../../kernel/src/screen/arrows.rs"]
mod arrows;
#[path = "../../../kernel/src/screen/boxes.rs"]
mod boxes;
#[path = "../../../kernel/src/screen/draw.rs"]
mod draw;
#[path = "../../../kernel/src/screen/lumen.rs"]
mod lumen;
#[path = "../../../kernel/src/screen/term.rs"]
mod term;

use term::{Cell, Term, COLS, ROWS};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut input = Vec::new();
    std::io::stdin().read_to_end(&mut input).unwrap();
    let mut grid = [[Cell::BLANK; COLS]; ROWS];
    if args[1] == "picture" {
        let mut term = Box::new(Term::new());
        term.feed(&input);
        term.copy_to(&mut grid);
        let mut page = vec![0u32; draw::WIDTH * draw::HEIGHT];
        for (y, line) in grid.iter().enumerate() {
            for (x, &cell) in line.iter().enumerate() {
                draw::cell(&mut page, x, y, cell);
            }
        }
        let mut out = format!("P6 {} {} 255\n", draw::WIDTH, draw::HEIGHT).into_bytes();
        out.extend(page.iter().flat_map(|p| p.to_be_bytes()[1..].to_vec()));
        std::fs::write(&args[2], out).unwrap();
        return;
    }
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    let mut rest = &input[..];
    while !rest.is_empty() {
        let (size, tail) = rest.split_at(4);
        let (case, tail) = tail.split_at(u32::from_le_bytes(size.try_into().unwrap()) as usize);
        rest = tail;
        let mut term = Box::new(Term::new());
        // In pieces, as programs write.
        case.chunks(7).for_each(|part| term.feed(part));
        for y in 0..ROWS {
            for cell in term.line(y) {
                out.write_all(&cell.ch.to_le_bytes()).unwrap();
                out.write_all(&[cell.fg, cell.bg]).unwrap();
            }
        }
        let (x, y) = term.cursor().unwrap_or((255, 255));
        out.write_all(&[x as u8, y as u8]).unwrap();
    }
}
