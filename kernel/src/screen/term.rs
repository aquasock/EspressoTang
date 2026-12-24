//! The terminal on the screen: bytes in, a grid of characters out. Nothing
//! here touches the hardware, so tests/screen runs it on the PC.
//!
//! What xterm does with them: CR, LF, BS, TAB, UTF-8 (one cell a character),
//! the cursor's movements, erasing, and colours. There are no scroll regions,
//! no inserting and deleting, and no history.

pub const COLS: usize = 91;
pub const ROWS: usize = 36;

const FG: u8 = 7;
const BG: u8 = 0;

/// A character of the basic plane and its colours, of xterm's 256.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Cell {
    pub ch: u16,
    pub fg: u8,
    pub bg: u8,
}

impl Cell {
    pub const BLANK: Cell = Cell { ch: b' ' as u16, fg: FG, bg: BG };

    pub fn inverse(self) -> Cell {
        Cell { ch: self.ch, fg: self.bg, bg: self.fg }
    }
}

#[derive(Clone, Copy)]
struct Pen {
    fg: u8,
    bg: u8,
    bold: bool,
    inverse: bool,
}

impl Pen {
    const PLAIN: Pen = Pen { fg: FG, bg: BG, bold: false, inverse: false };

    fn cell(self, ch: u16) -> Cell {
        let fg = if self.bold && self.fg < 8 { self.fg + 8 } else { self.fg };
        let cell = Cell { ch, fg, bg: self.bg };
        if self.inverse { cell.inverse() } else { cell }
    }
}

#[derive(Clone, Copy)]
enum State {
    Text,
    Escape,
    /// ESC and an intermediate byte: one more ends it.
    Designate,
    Csi,
    /// An operating system command, until BEL or ESC \.
    Title,
}

const PARAMS: usize = 16;

pub struct Term {
    /// Line `y` of the screen is `lines[(top + y) % ROWS]`, so that scrolling
    /// clears one line and moves none.
    lines: [[Cell; COLS]; ROWS],
    top: usize,
    x: usize,
    y: usize,
    /// The last column was written: the next character goes on the next line.
    wrap: bool,
    pen: Pen,
    saved: (usize, usize, Pen),
    cursor_on: bool,
    state: State,
    params: [u16; PARAMS],
    count: usize,
    private: bool,
    /// The character so far, and the bytes still to come.
    code: u32,
    more: u8,
    least: u32,
    /// Changes whenever the grid may have.
    pub changes: u32,
}

impl Term {
    pub const fn new() -> Self {
        Self {
            lines: [[Cell::BLANK; COLS]; ROWS],
            top: 0,
            x: 0,
            y: 0,
            wrap: false,
            pen: Pen::PLAIN,
            saved: (0, 0, Pen::PLAIN),
            cursor_on: true,
            state: State::Text,
            params: [0; PARAMS],
            count: 0,
            private: false,
            code: 0,
            more: 0,
            least: 0,
            changes: 1,
        }
    }

    pub fn line(&self, y: usize) -> &[Cell; COLS] {
        &self.lines[(self.top + y) % ROWS]
    }

    fn line_mut(&mut self, y: usize) -> &mut [Cell; COLS] {
        &mut self.lines[(self.top + y) % ROWS]
    }

    /// (column, line), if it is shown.
    pub fn cursor(&self) -> Option<(usize, usize)> {
        self.cursor_on.then_some((self.x, self.y))
    }

    /// What the screen shows: the grid with the cursor in it.
    pub fn copy_to(&self, out: &mut [[Cell; COLS]; ROWS]) {
        for (y, line) in out.iter_mut().enumerate() {
            *line = *self.line(y);
        }
        if let Some((x, y)) = self.cursor() {
            out[y][x] = out[y][x].inverse();
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        bytes.iter().for_each(|&b| self.byte(b));
        self.changes = self.changes.wrapping_add(1);
    }

    fn byte(&mut self, byte: u8) {
        if self.more > 0 && byte & 0xc0 != 0x80 {
            self.more = 0;
            self.put(u32::MAX);
        }
        match byte {
            0x1b => return self.state = State::Escape,
            0x18 | 0x1a => return self.state = State::Text,
            0x07 if matches!(self.state, State::Title) => return self.state = State::Text,
            _ if matches!(self.state, State::Title) => return,
            0..=0x1f => return self.control(byte),
            0x7f => return,
            _ => {}
        }
        match self.state {
            State::Text => self.text(byte),
            State::Escape => self.escape(byte),
            State::Designate => self.state = State::Text,
            State::Csi => self.csi(byte),
            State::Title => {}
        }
    }

    fn control(&mut self, byte: u8) {
        match byte {
            0x08 => self.go(self.x.saturating_sub(1), self.y),
            b'\t' => self.go((self.x / 8 + 1) * 8, self.y),
            b'\n' | 0x0b | 0x0c => self.line_feed(),
            b'\r' => self.go(0, self.y),
            _ => {}
        }
    }

    fn text(&mut self, byte: u8) {
        match byte {
            0x80..=0xbf if self.more > 0 => {
                self.code = self.code << 6 | (byte & 0x3f) as u32;
                self.more -= 1;
                if self.more == 0 {
                    self.put(if self.code < self.least { u32::MAX } else { self.code });
                }
            }
            0xc0..=0xdf => (self.code, self.more, self.least) = (byte as u32 & 0x1f, 1, 0x80),
            0xe0..=0xef => (self.code, self.more, self.least) = (byte as u32 & 0x0f, 2, 0x800),
            0xf0..=0xf7 => (self.code, self.more, self.least) = (byte as u32 & 0x07, 3, 0x10000),
            0x80.. => self.put(u32::MAX),
            _ => self.put(byte as u32),
        }
    }

    /// Write a character; one the grid cannot hold becomes U+FFFD.
    fn put(&mut self, code: u32) {
        if (0x80..0xa0).contains(&code) {
            return;
        }
        if self.wrap {
            self.go(0, self.y);
            self.line_feed();
        }
        let cell = self.pen.cell(u16::try_from(code).unwrap_or(0xfffd));
        let (x, y) = (self.x, self.y);
        self.line_mut(y)[x] = cell;
        if x + 1 < COLS {
            self.x += 1;
        } else {
            self.wrap = true;
        }
    }

    fn line_feed(&mut self) {
        if self.y + 1 < ROWS {
            self.y += 1;
        } else {
            self.top = (self.top + 1) % ROWS;
            let blank = self.blank();
            self.line_mut(ROWS - 1).fill(blank);
        }
    }

    fn go(&mut self, x: usize, y: usize) {
        self.x = x.min(COLS - 1);
        self.y = y.min(ROWS - 1);
        self.wrap = false;
    }

    /// What erasing leaves: the colours in use, without a character.
    fn blank(&self) -> Cell {
        self.pen.cell(b' ' as u16)
    }

    fn escape(&mut self, byte: u8) {
        self.state = State::Text;
        match byte {
            b'[' => {
                self.state = State::Csi;
                self.params = [0; PARAMS];
                self.count = 0;
                self.private = false;
            }
            b']' | b'P' | b'X' | b'^' | b'_' => self.state = State::Title,
            0x20..=0x2f => self.state = State::Designate,
            b'7' => self.saved = (self.x, self.y, self.pen),
            b'8' => self.restore(),
            b'c' => *self = Self { changes: self.changes, ..Self::new() },
            _ => {}
        }
    }

    fn restore(&mut self) {
        let (x, y, pen) = self.saved;
        self.go(x, y);
        self.pen = pen;
    }

    fn csi(&mut self, byte: u8) {
        match byte {
            b'0'..=b'9' => {
                if let Some(p) = self.params.get_mut(self.count) {
                    *p = p.saturating_mul(10).saturating_add((byte - b'0') as u16);
                }
            }
            b';' | b':' => self.count += 1,
            0x3c..=0x3f => self.private = true,
            0x20..=0x2f => {}
            _ => {
                self.state = State::Text;
                self.command(byte);
            }
        }
    }

    fn command(&mut self, byte: u8) {
        let raw = |i: usize| self.params.get(i).copied().unwrap_or(0) as usize;
        let (n, m) = (raw(0).max(1), raw(1).max(1));
        let (x, y) = (self.x, self.y);
        if self.private {
            if raw(0) == 25 && matches!(byte, b'h' | b'l') {
                self.cursor_on = byte == b'h';
            }
            return;
        }
        match byte {
            b'A' => self.go(x, y.saturating_sub(n)),
            b'B' => self.go(x, y + n),
            b'C' => self.go(x + n, y),
            b'D' => self.go(x.saturating_sub(n), y),
            b'E' => self.go(0, y + n),
            b'F' => self.go(0, y.saturating_sub(n)),
            b'G' => self.go(n - 1, y),
            b'd' => self.go(x, n - 1),
            b'H' | b'f' => self.go(m - 1, n - 1),
            b'J' => self.erase_screen(raw(0)),
            b'K' => self.erase_line(raw(0)),
            b'm' => self.colours(),
            b's' => self.saved = (x, y, self.pen),
            b'u' => self.restore(),
            _ => {}
        }
    }

    fn erase_line(&mut self, how: usize) {
        // A full line keeps its last character: the cursor is past it.
        let after = self.x + self.wrap as usize;
        let (from, to) = match how {
            0 => (after, COLS),
            1 => (0, self.x + 1),
            2 => (0, COLS),
            _ => return,
        };
        let (y, blank) = (self.y, self.blank());
        self.line_mut(y)[from..to].fill(blank);
    }

    fn erase_screen(&mut self, how: usize) {
        let lines = match how {
            0 => self.y + 1..ROWS,
            1 => 0..self.y,
            2 | 3 => 0..ROWS,
            _ => return,
        };
        let blank = self.blank();
        for y in lines {
            self.line_mut(y).fill(blank);
        }
        if how < 2 {
            self.erase_line(how);
        }
    }

    fn colours(&mut self) {
        let params = self.params;
        let mut rest = params[..(self.count + 1).min(PARAMS)].iter().copied();
        while let Some(p) = rest.next() {
            let low = (p % 10) as u8;
            match p {
                0 => self.pen = Pen::PLAIN,
                1 => self.pen.bold = true,
                7 => self.pen.inverse = true,
                22 => self.pen.bold = false,
                27 => self.pen.inverse = false,
                30..=37 => self.pen.fg = low,
                39 => self.pen.fg = FG,
                40..=47 => self.pen.bg = low,
                49 => self.pen.bg = BG,
                90..=97 => self.pen.fg = 8 + low,
                100..=107 => self.pen.bg = 8 + low,
                38 | 48 => {
                    let colour = match rest.next() {
                        Some(5) => rest.next().map(|n| n as u8),
                        Some(2) => {
                            let mut level = || rest.next().map(|v| cube_level(v.min(255) as u8));
                            match (level(), level(), level()) {
                                (Some(r), Some(g), Some(b)) => Some(16 + 36 * r + 6 * g + b),
                                _ => None,
                            }
                        }
                        _ => None,
                    };
                    match colour {
                        Some(c) if p == 38 => self.pen.fg = c,
                        Some(c) => self.pen.bg = c,
                        None => return,
                    }
                }
                _ => {}
            }
        }
    }
}

/// The nearest of the colour cube's six levels.
fn cube_level(v: u8) -> u8 {
    match v {
        0..=47 => 0,
        48..=114 => 1,
        _ => (v - 35) / 40,
    }
}
