// SPDX-License-Identifier: GPL-3.0-or-later
//! Random changes to a volume, beside a model of what it should then hold.
//!
//! At some writes to the card the power is taken to have gone: the card as it
//! is at that moment must be a sound volume, with every closed file on it.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};

use crate::arch::timer;
use crate::fat32::Fat32;
use crate::prelude::*;
use crate::sd;
use crate::vfs::inode::{FileSystem, Inode, InodeKind};

type Path = Vec<String>;

/// What must be on the card whenever the power goes.
#[derive(Default)]
struct Promise {
    files: BTreeMap<Path, Vec<u8>>,
    /// A file being added to: as much of this as its size there says.
    growing: Option<(Path, Vec<u8>)>,
    /// A file on its way from one name to another: under one of them.
    moving: Option<(Path, Path, Vec<u8>)>,
}

thread_local! {
    static PROMISE: RefCell<Promise> = RefCell::default();
    static CUTS: Cell<u32> = const { Cell::new(0) };
    static CHANCE: Cell<u64> = const { Cell::new(0) };
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 16
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }
}

fn node(fs: &Fat32, path: &[String]) -> KResult<Arc<dyn Inode>> {
    path.iter().try_fold(fs.root(), |dir, name| dir.lookup(name))
}

fn whole(file: &Arc<dyn Inode>) -> KResult<Vec<u8>> {
    let mut data = vec![0; file.size() as usize];
    let mut done = 0;
    while done < data.len() {
        match file.read_at(done as u64, &mut data[done..])? {
            0 => return Err(KError::Corrupt),
            n => done += n,
        }
    }
    Ok(data)
}

/// Everything on a volume; directories have no contents.
fn tree(dir: &Arc<dyn Inode>, path: &mut Path, out: &mut BTreeMap<Path, Option<Vec<u8>>>) -> KResult<()> {
    for i in 0.. {
        let Some(entry) = dir.readdir(i)? else { break };
        let node = dir.lookup(&entry.name)?;
        assert_eq!(entry.meta.unwrap().size, node.size(), "{path:?} {}", entry.name);
        path.push(entry.name);
        if entry.kind == InodeKind::Dir {
            assert!(out.insert(path.clone(), None).is_none(), "{path:?} twice");
            tree(&node, path, out)?;
        } else {
            assert!(out.insert(path.clone(), Some(whole(&node)?)).is_none(), "{path:?} twice");
        }
        path.pop();
    }
    Ok(())
}

/// The clusters of every chain that an entry names: allocated, each in one
/// chain, and enough for the size.
fn sound(moving: bool) {
    sd::CARD.with_borrow(|card| {
        let le = |at: usize| u32::from_le_bytes(card[at..at + 4].try_into().unwrap());
        let start = if &card[82..90] == b"FAT32   " { 0 } else { le(454) as usize * 512 };
        let half = |at: usize| le(start + at) as usize & 0xffff;
        let cluster = card[start + 13] as usize * 512;
        let fat = start + half(14) * 512;
        let data = fat + card[start + 16] as usize * le(start + 36) as usize * 512;
        let mut used = BTreeMap::new();
        let mut chain = |first: u32, what: &str| {
            let (mut c, mut all) = (first, Vec::new());
            while c < 0x0fff_fff8 {
                assert!(c >= 2, "{what} leads to a free cluster");
                if let Some(other) = used.insert(c, first) {
                    assert!(moving && other == first, "{what} shares cluster {c}");
                    used.remove(&c);        // this once, by both its names
                }
                all.push(data + (c as usize - 2) * cluster);
                c = le(fat + c as usize * 4) & 0x0fff_ffff;
            }
            all
        };
        let mut dirs = vec![le(start + 44)];
        while let Some(first) = dirs.pop() {
            let parts = chain(first, "a directory");
            let entries = parts.iter().flat_map(|&at| card[at..at + cluster].chunks_exact(32));
            for e in entries.take_while(|e| e[0] != 0) {
                if e[0] == 0xe5 || e[0] == b'.' || e[11] & 0x08 != 0 {
                    continue;
                }
                let first = u32::from(e[20]) << 16 | u32::from(e[21]) << 24 | u32::from(e[26]) | u32::from(e[27]) << 8;
                let size = u32::from_le_bytes(e[28..32].try_into().unwrap()) as usize;
                if e[11] & 0x10 != 0 {
                    dirs.push(first);
                } else if first == 0 {
                    assert_eq!(size, 0);
                } else {
                    assert!(chain(first, "a file").len() * cluster >= size, "a chain too short");
                }
            }
        }
    });
}

/// The power goes: what does the card hold?
pub fn after_write() {
    let mut r = Random(CHANCE.get());
    if CHANCE.get() == 0 {
        return;
    }
    let cut = r.below(12) == 0;
    CHANCE.set(r.0);
    if !cut {
        return;
    }
    CUTS.set(CUTS.get() + 1);
    CHANCE.set(0);
    PROMISE.with_borrow(|promise| {
        sound(promise.moving.is_some());
        let fs = Fat32::open().expect("a volume");
        let there = |path: &Path, data: &Vec<u8>| node(&fs, path).and_then(|n| whole(&n)).is_ok_and(|d| d == *data);
        let skip = r.below(4);
        for (path, data) in promise.files.iter().skip(skip).step_by(4) {
            assert!(there(path, data), "lost {path:?}");
        }
        if let Some((path, data)) = &promise.growing {
            if let Ok(file) = node(&fs, path) {
                assert!(data.starts_with(&whole(&file).unwrap()), "{path:?} has what was never written");
            }
        }
        if let Some((from, to, data)) = &promise.moving {
            assert!(there(from, data) || there(to, data), "lost {from:?} or {to:?}");
        }
    });
    CHANCE.set(r.0);
}

struct Work {
    fs: Arc<Fat32>,
    r: Random,
    model: BTreeMap<Path, Option<Vec<u8>>>,
    open: Vec<(Path, Arc<dyn Inode>)>,
}

fn promise(change: impl FnOnce(&mut Promise)) {
    PROMISE.with_borrow_mut(change);
}

impl Work {
    fn a_name(&mut self) -> String {
        let n = self.r.below(40);
        match self.r.below(9) {
            0 => format!("F{n}.TXT"),
            1 => format!("lower{n}.c"),
            2 => format!("Mixed{n}.Txt"),
            3 => format!("a longer name, number {n}.text"),
            4 => format!("{}{n}", "x".repeat(self.r.below(240))),
            5 => format!("\u{e9}t\u{e9} \u{65e5}\u{672c} {n} \u{1f600}"),
            6 => format!(".dot{n}"),
            7 => format!("con.{n}"),
            _ => format!("a.b+c.d{n}"),
        }
    }

    fn pick(&mut self, directory: bool) -> Option<Path> {
        let all: Vec<_> = self.model.iter().filter(|(_, d)| d.is_none() == directory).map(|(p, _)| p.clone()).collect();
        (!all.is_empty()).then(|| all[self.r.below(all.len())].clone())
    }

    fn a_directory(&mut self) -> Path {
        if self.r.below(3) == 0 { vec![] } else { self.pick(true).unwrap_or_default() }
    }

    /// The path as the model has it, whatever the case.
    fn existing(&self, path: &Path) -> Option<Path> {
        let lower = |p: &Path| p.iter().map(|s| s.to_lowercase()).collect::<Vec<_>>();
        self.model.keys().find(|p| lower(p) == lower(path)).cloned()
    }

    fn is_open(&self, path: &Path) -> bool {
        self.open.iter().any(|(p, _)| p == path)
    }

    fn close(&mut self, i: usize) -> KResult<()> {
        let (path, file) = self.open.swap_remove(i);
        if !self.is_open(&path) {
            let data = self.model[&path].clone().unwrap();
            promise(|p| p.growing = Some((path.clone(), data.clone())));
            file.on_close()?;
            promise(|p| {
                p.growing = None;
                p.files.insert(path, data);
            });
        }
        Ok(())
    }

    fn write(&mut self, path: &Path, file: &Arc<dyn Inode>) -> KResult<()> {
        promise(|p| drop(p.files.remove(path)));
        let old = self.model[path].as_ref().unwrap().len();
        let at = match self.r.below(6) {
            0 if old != 0 => self.r.below(old),
            1 => old + self.r.below(3000),
            _ => old,
        };
        let most = [40, 600, 5000, 40_000, 300_000][self.r.below(5)];
        let len = self.r.below(most) + 1;
        let new = self.r.bytes(len);
        let data = self.model.get_mut(path).unwrap().as_mut().unwrap();
        data.resize(old.max(at + len), 0);
        data[at..at + len].copy_from_slice(&new);
        if at >= old {
            promise(|p| p.growing = Some((path.clone(), data.clone())));
        }
        let mut done = 0;
        while done < len {
            let piece = (self.r.below(most) + 1).min(len - done);
            assert_eq!(file.write_at((at + done) as u64, &new[done..done + piece])?, piece);
            done += piece;
        }
        promise(|p| p.growing = None);
        Ok(())
    }

    fn step(&mut self) -> KResult<()> {
        timer::pass(self.r.below(400) as u64);
        if self.r.below(3) == 0 {
            self.fs.tick();
        }
        match self.r.below(20) {
            0..=5 => {                  // open, perhaps empty, and write
                let mut path = self.a_directory();
                let parent = node(&self.fs, &path)?;
                path.push(self.a_name());
                let file = match self.existing(&path) {
                    Some(old) => {
                        if self.model[&old].is_none() {
                            assert_eq!(parent.create(path.last().unwrap(), InodeKind::File).err(), Some(KError::AlreadyExists));
                            return Ok(());
                        }
                        let file = parent.lookup(path.last().unwrap())?;
                        path = old;
                        if self.r.below(2) == 0 {
                            promise(|p| drop(p.files.remove(&path)));
                            file.truncate(0)?;
                            self.model.insert(path.clone(), Some(vec![]));
                        }
                        file
                    }
                    None => {
                        let file = parent.create(path.last().unwrap(), InodeKind::File)?;
                        self.model.insert(path.clone(), Some(vec![]));
                        file
                    }
                };
                self.open.push((path.clone(), file.clone()));
                self.write(&path, &file)?;
                if self.r.below(3) != 0 {
                    self.close(self.open.len() - 1)?;
                }
            }
            6..=8 if !self.open.is_empty() => {
                let (path, file) = self.open[self.r.below(self.open.len())].clone();
                self.write(&path, &file)?;
                assert!(whole(&file)? == *self.model[&path].as_ref().unwrap(), "{path:?}");
            }
            9..=10 if !self.open.is_empty() => {
                let i = self.r.below(self.open.len());
                self.close(i)?;
            }
            11 => {
                let mut path = self.a_directory();
                if path.len() < 5 {
                    let parent = node(&self.fs, &path)?;
                    path.push(self.a_name());
                    let made = parent.create(path.last().unwrap(), InodeKind::Dir);
                    if self.existing(&path).is_some() {
                        assert_eq!(made.err(), Some(KError::AlreadyExists));
                    } else {
                        made?;
                        self.model.insert(path, None);
                    }
                }
            }
            12..=14 => {
                let directory = self.r.below(4) == 0;
                let Some(path) = self.pick(directory) else { return Ok(()) };
                let parent = node(&self.fs, &path[..path.len() - 1])?;
                let full = self.model.keys().any(|p| p.len() > path.len() && p.starts_with(&path));
                if full || self.is_open(&path) {
                    assert_eq!(parent.unlink(path.last().unwrap()), Err(KError::Busy));
                } else {
                    promise(|p| drop(p.files.remove(&path)));
                    parent.unlink(path.last().unwrap())?;
                    self.model.remove(&path);
                }
            }
            15..=17 => {
                let directory = self.r.below(5) == 0;
                let Some(from) = self.pick(directory) else { return Ok(()) };
                let mut to = from.clone();
                *to.last_mut().unwrap() = match self.r.below(4) {
                    0 => from.last().unwrap().to_uppercase(),
                    1 => {              // over another in the same directory
                        let beside = |p: &&Path| p.len() == from.len() && p[..p.len() - 1] == from[..from.len() - 1];
                        let all: Vec<_> = self.model.keys().filter(beside).cloned().collect();
                        all[self.r.below(all.len())].last().unwrap().clone()
                    }
                    _ => self.a_name(),
                };
                let parent = node(&self.fs, &from[..from.len() - 1])?;
                let old = self.existing(&to).filter(|old| *old != from);
                let (a, b) = (from.last().unwrap(), to.last().unwrap());
                if let Some(old) = &old {
                    let files = !directory && self.model[old].is_some();
                    if !files || self.is_open(old) {
                        let e = if files { KError::Busy } else { KError::AlreadyExists };
                        assert_eq!(parent.rename_child(a, b), Err(e));
                        return Ok(());
                    }
                }
                promise(|p| {
                    p.files.retain(|path, _| !path.starts_with(&from) && Some(path) != old.as_ref());
                    if let Some(data) = self.model[&from].as_ref().filter(|_| !self.open.iter().any(|(p, _)| *p == from)) {
                        p.moving = Some((from.clone(), to.clone(), data.clone()));
                    } else {
                        p.moving = Some((vec![], vec![], vec![]));
                    }
                });
                if p_moving_is_empty() {
                    CHANCE_HELD.set(CHANCE.replace(0));
                }
                let renamed = parent.rename_child(a, b);
                if CHANCE.get() == 0 {
                    CHANCE.set(CHANCE_HELD.replace(0));
                }
                renamed?;
                promise(|p| p.moving = None);
                // Replacing a file keeps that one's name.
                let to = old.unwrap_or(to);
                for path in self.model.keys().filter(|p| p.starts_with(&from)).cloned().collect::<Vec<_>>() {
                    let new = [&to[..], &path[to.len()..]].concat();
                    let data = self.model.remove(&path).unwrap();
                    for (open, _) in self.open.iter_mut().filter(|(p, _)| *p == path) {
                        *open = new.clone();
                    }
                    if let Some(data) = data.as_ref().filter(|_| !self.is_open(&new)) {
                        promise(|p| drop(p.files.insert(new.clone(), data.clone())));
                    }
                    self.model.insert(new, data);
                }
            }
            18 => {
                self.fs.sync()?;
                sound(false);
                // A directory in use, as one mounted elsewhere is, stays.
                let held = self.fs.root().create("held", InodeKind::Dir)?;
                assert_eq!(self.fs.root().unlink("HELD"), Err(KError::Busy));
                drop(held);
                self.fs.root().unlink("held")?;
            }
            _ => {
                for name in ["", "a/b", "a:b", "end.", "end ", "tab\t", &"y".repeat(256)] {
                    assert!(self.fs.root().create(name, InodeKind::File).is_err(), "{name:?}");
                }
            }
        }
        Ok(())
    }

    fn compare(&self, fs: &Fat32) {
        let mut found = BTreeMap::new();
        tree(&fs.root(), &mut vec![], &mut found).expect("a whole tree");
        let names = |t: &BTreeMap<Path, Option<Vec<u8>>>| t.keys().cloned().collect::<BTreeSet<_>>();
        let differ: Vec<_> = names(&found).symmetric_difference(&names(&self.model)).cloned().collect();
        assert!(differ.is_empty(), "names differ: {differ:?}");
        for (path, data) in &self.model {
            assert!(found[path] == *data, "{path:?} differs");
        }
    }
}

thread_local! {
    static CHANCE_HELD: Cell<u64> = const { Cell::new(0) };
}

fn p_moving_is_empty() -> bool {
    PROMISE.with_borrow(|p| p.moving.as_ref().is_some_and(|m| m.0.is_empty()))
}

/// Writes until the volume is full, which must refuse and lose nothing.
fn fill(work: &mut Work) {
    let file = work.fs.root().create("filler", InodeKind::File).unwrap();
    let mut data = Vec::new();
    let end = loop {
        let new = work.r.bytes(700_001);
        match file.write_at(data.len() as u64, &new) {
            Ok(_) => data.extend(new),
            Err(e) => break e,
        }
    };
    assert_eq!(end, KError::NoSpace);
    file.on_close().unwrap();
    assert!(whole(&file).unwrap() == data);
    drop(file);
    work.model.insert(vec!["filler".into()], Some(data));
    work.compare(&work.fs);
    work.fs.root().unlink("filler").unwrap();
    work.model.remove(&vec!["filler".to_string()]);
}

/// `fail`: the card refuses every write after so many.
pub fn run(seed: u64, steps: u32, full: bool, fail: Option<u64>) {
    let fs = Fat32::open().expect("a volume");
    let mut model = BTreeMap::new();
    tree(&fs.root(), &mut vec![], &mut model).unwrap();
    promise(|p| p.files = model.iter().filter_map(|(k, v)| Some((k.clone(), v.clone()?))).collect());
    let mut work = Work { fs, r: Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1), model, open: vec![] };
    CHANCE.set(seed | 1);
    if let Some(after) = fail {
        sd::FAIL_AFTER.set(after);
        let error = (0..steps).find_map(|_| work.step().err());
        assert_eq!(error, Some(KError::IoError));
        CHANCE.set(0);
        sound(true);
        for _ in 0..50 {
            timer::pass(700);
            work.fs.tick();
            assert!(work.fs.root().create("one more", InodeKind::File).is_err());
        }
        return;
    }
    for i in 0..steps {
        work.step().unwrap_or_else(|e| panic!("step {i}: {e:?}"));
        if i % 100 == 0 {
            work.compare(&work.fs);
        }
    }
    CHANCE.set(0);
    while !work.open.is_empty() {
        work.close(0).unwrap();
    }
    if full {
        fill(&mut work);
    }
    timer::pass(1000);
    work.fs.tick();
    let again = Fat32::open().unwrap();
    assert!(!again.unchecked(), "left marked as in use");
    work.compare(&again);
    sound(false);
    eprintln!("{steps} changes, {} power cuts, {} files and directories left", CUTS.get(), work.model.len());
}

/// Look every name of a large directory up: in order, which must take few
/// reads, and in any order, while entries come, go and move.
pub fn find() -> String {
    const FILES: usize = 800;
    let fs = Fat32::open().expect("a volume");
    let root = fs.root();
    let dir = root.create("games", InodeKind::Dir).unwrap();
    let mut names: Vec<String> = (0..FILES).map(|i| format!("A Game with a longer name, {i:03} (USA).zip")).collect();
    for (i, name) in names.iter().enumerate() {
        let file = dir.create(name, InodeKind::File).unwrap();
        file.write_at(0, &vec![1; i + 1]).unwrap();
        file.on_close().unwrap();
    }
    let size = |name: &str| root.lookup("games").and_then(|dir| dir.lookup(name)).map(|file| file.size() as usize);
    let reads = || sd::READS.get().0;

    let before = reads();
    for (i, name) in names.iter().enumerate() {
        assert_eq!(size(name), Ok(i + 1), "{name}");
    }
    let in_order = reads() - before;
    assert!(in_order < 4 * FILES as u64, "{in_order} reads for {FILES} names in order");

    let mut r = Random(0x1234_5678_9abc_def1);
    let mut sizes: Vec<usize> = (1..=FILES).collect();
    for step in 0..3000 {
        let i = r.below(names.len());
        let shown = match r.below(3) {
            0 => names[i].to_uppercase(),
            1 => names[i].to_lowercase(),
            _ => names[i].clone(),
        };
        assert_eq!(size(&shown), Ok(sizes[i]), "{shown}");
        assert_eq!(size(&format!("{shown}x")), Err(KError::NotFound));
        match r.below(12) {
            // Gone right after it was found.
            0 => {
                dir.unlink(&shown).unwrap();
                assert_eq!(size(&shown), Err(KError::NotFound), "{shown} is gone");
                names.swap_remove(i);
                sizes.swap_remove(i);
            }
            1 => {
                let new = format!("Another name {step}.zip");
                dir.rename_child(&shown, &new).unwrap();
                assert_eq!(size(&shown), Err(KError::NotFound), "{shown} has moved");
                names[i] = new;
                assert_eq!(size(&names[i]), Ok(sizes[i]));
            }
            2 => {
                let file = dir.lookup(&shown).unwrap();
                file.write_at(sizes[i] as u64, &[2; 9]).unwrap();
                file.on_close().unwrap();
                sizes[i] += 9;
                drop(file);
                assert_eq!(size(&shown), Ok(sizes[i]), "{shown} has grown");
            }
            3 => {
                let name = format!("New {step}");
                assert_eq!(size(&name), Err(KError::NotFound));
                dir.create(&name, InodeKind::File).unwrap();
                assert_eq!(size(&name), Ok(0), "{name} is new");
                names.push(name);
                sizes.push(0);
            }
            _ => {}
        }
    }
    format!("{FILES} names in order in {in_order} reads; 3000 in any order, of a directory that changes")
}
