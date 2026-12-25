// SPDX-License-Identifier: GPL-3.0-or-later
//! The parts messages are made of (RFC 4251, section 5). After EspressoOS's
//! ssh/proto.rs, MIT, Copyright (c) 2026 Jorge Gaspar Beltre Rivera.

use alloc::vec::Vec;

#[derive(Default)]
pub struct Writer(pub Vec<u8>);

impl Writer {
    /// A message of this type.
    pub fn message(kind: u8) -> Self {
        Self(Vec::from([kind]))
    }

    pub fn byte(mut self, value: u8) -> Self {
        self.0.push(value);
        self
    }

    pub fn number(mut self, value: u32) -> Self {
        self.0.extend_from_slice(&value.to_be_bytes());
        self
    }

    pub fn raw(mut self, bytes: &[u8]) -> Self {
        self.0.extend_from_slice(bytes);
        self
    }

    pub fn string(self, bytes: &[u8]) -> Self {
        self.number(bytes.len() as u32).raw(bytes)
    }

    /// A number of any size that is not negative, its first byte the highest.
    pub fn mpint(self, bytes: &[u8]) -> Self {
        let start = bytes.iter().position(|&b| b != 0).unwrap_or(bytes.len());
        let bytes = &bytes[start..];
        let zero: &[u8] = if bytes.first().is_some_and(|&b| b >= 0x80) { &[0] } else { &[] };
        self.number((zero.len() + bytes.len()) as u32).raw(zero).raw(bytes)
    }
}

/// None once something is missing.
pub struct Reader<'a>(pub &'a [u8]);

impl<'a> Reader<'a> {
    pub fn raw(&mut self, n: usize) -> Option<&'a [u8]> {
        let (part, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(part)
    }

    pub fn byte(&mut self) -> Option<u8> {
        self.raw(1).map(|b| b[0])
    }

    pub fn flag(&mut self) -> Option<bool> {
        self.byte().map(|b| b != 0)
    }

    pub fn number(&mut self) -> Option<u32> {
        self.raw(4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn string(&mut self) -> Option<&'a [u8]> {
        let n = self.number()?;
        self.raw(n as usize)
    }

    pub fn end(&self) -> Option<()> {
        self.0.is_empty().then_some(())
    }
}
