//! FAT32 on the SD card.
//!
//! From EspressoWatch's `fat32.rs`: its rules for names, for damaged volumes
//! and for the order of writes. Data goes to the card first, then the FAT that
//! holds it, then the directory entry that names it; what is removed goes the
//! other way round. So losing power leaves at worst clusters no file has, which
//! a PC's check gives back, and never two files on the same clusters.
//!
//! Reads and writes go to the card in runs of sectors. A file's new data waits
//! in memory until there is a piece of it, and a changed FAT sector until
//! something depends on it. Closing a file stores it, and `tick` stores the
//! rest and marks the volume clean once nothing has changed for a second.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec;
use core::ops::Range;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

use portable_atomic_util::Weak;

use crate::arch::sync::Mutex;
use crate::arch::timer::{uptime_ms, wall_us};
use crate::calendar::{self, Date};
use crate::prelude::*;
use crate::sd::{self, SECTOR};
use crate::vfs::inode::{
    default_mode, kind_code, DirEntry, FileSystem, FsStat, Inode, InodeKind, StatMeta,
};

const ENTRY: usize = 32;
const PER_SECTOR: u32 = (SECTOR / ENTRY) as u32;
/// FAT's own limit on a directory: 2 MiB of entries.
const MOST_ENTRIES: u32 = 65536;

const ATTR_READ_ONLY: u8 = 0x01;
const ATTR_VOLUME: u8 = 0x08;
const ATTR_DIRECTORY: u8 = 0x10;
const ATTR_ARCHIVE: u8 = 0x20;
const ATTR_LONG_NAME: u8 = 0x0f;

const FREE: u8 = 0xe5;
const END: u8 = 0;

/// The first value that ends a chain, and the one to end it with.
const CHAIN_END: u32 = 0x0fff_fff8;
const LAST: u32 = 0x0fff_ffff;

/// Two marks of a volume in use: a bit in the FAT's entry 1, clear, and one in
/// this byte of the boot sector, set. Windows and Linux each have their own.
const CLEAN: u32 = 1 << 27;
const STATE: usize = 65;

/// A file's new data is stored in pieces of this size, at multiples of it.
const PIECE: u32 = 128 << 10;
/// The most zeros to write for a file that is continued past its end.
const MOST_GAP: u32 = 1 << 20;
/// The directories to remember a search of, more than most paths have.
const MOST_SEARCHES: usize = 8;

fn le16(b: &[u8], at: usize) -> u32 {
    u16::from_le_bytes([b[at], b[at + 1]]) as u32
}

fn le32(b: &[u8], at: usize) -> u32 {
    le16(b, at) | le16(b, at + 2) << 16
}

fn signed(sector: &[u8]) -> bool {
    le16(sector, 510) == 0xaa55
}

/// One sector of the FAT, by its number there.
struct FatSector {
    n: u32,
    buf: [u8; SECTOR],
}

struct Fat {
    /// The sector changed last, which the card may not have yet, and another
    /// one, only looked at.
    changed: FatSector,
    unsaved: bool,
    looked: FatSector,
    /// Free clusters, if the volume says, and where to look for one.
    free: Option<u32>,
    hint: u32,
    /// The card says the volume is in use, since `saved_at` or earlier.
    in_use: bool,
    changed_at: u64,
    saved_at: u64,
}

struct Volume {
    start: u32,
    end: u32,
    /// The first sector of the FAT in use, of cluster 2, and of FSInfo.
    fat: u32,
    data: u32,
    info: Option<u32>,
    /// The copies of the FAT to keep, `fat_size` apart.
    copies: u32,
    fat_size: u32,
    sectors_per_cluster: u32,
    clusters: u32,
    root: u32,
    /// It was in use when it was opened: only a check may call it clean.
    unchecked: bool,
    /// Held through every operation. The locks below are each for a moment.
    turn: Mutex<()>,
    links: Mutex<Fat>,
    /// The files and directories in use, by the entry that names them, so that
    /// each is one.
    files: Mutex<BTreeMap<(u32, u32), Weak<Node>>>,
    /// Counts changes to directories.
    generation: AtomicU32,
    /// Where the last searches of some directories ended, the latest last:
    /// the generation, and a scan that starts with the entry found.
    searches: Mutex<Vec<(u32, Scan)>>,
    /// A write failed, so what the card holds is not known any more.
    broken: AtomicBool,
}

/// A cluster's number in its chain, and the cluster.
type Place = Option<(u32, u32)>;

impl Volume {
    fn open() -> KResult<Volume> {
        let mut buf = [0; SECTOR];
        sd::read(0, &mut buf)?;
        if !signed(&buf) {
            return Err(KError::Corrupt);
        }
        // A partition, or a card formatted whole.
        let mut start = 0;
        if &buf[82..90] != b"FAT32   " {
            let entry = (0..4).map(|i| 446 + 16 * i).find(|&at| matches!(buf[at + 4], 0x0b | 0x0c));
            start = le32(&buf, entry.ok_or(KError::NotSupported)? + 8);
            sd::read(start, &mut buf)?;
            if !signed(&buf) {
                return Err(KError::Corrupt);
            }
        }
        let sectors_per_cluster = buf[13] as u32;
        let reserved = le16(&buf, 14);
        let fats = buf[16] as u32;
        let total = le32(&buf, 32);
        let fat_size = le32(&buf, 36);
        // FAT12 and 16 have a root directory of a fixed size, and no fat_size.
        if le16(&buf, 11) != SECTOR as u32 || le16(&buf, 17) != 0 || fat_size == 0 {
            return Err(KError::NotSupported);
        }
        let tables = fats as u64 * fat_size as u64 + reserved as u64;
        if !sectors_per_cluster.is_power_of_two() || fats == 0 || reserved == 0
            || tables >= total as u64 || start as u64 + total as u64 > u32::MAX as u64
        {
            return Err(KError::Corrupt);
        }
        // Bit 7: only the FAT numbered here is kept up to date.
        let flags = le16(&buf, 40);
        let (active, copies) = if flags & 0x80 != 0 { (flags & 0xf, 1) } else { (0, fats) };
        let clusters = ((total - tables as u32) / sectors_per_cluster)
            .min(fat_size.saturating_mul(128).saturating_sub(2));
        let root = le32(&buf, 44);
        if active >= fats || !(2..clusters + 2).contains(&root) {
            return Err(KError::Corrupt);
        }
        let info = le16(&buf, 48);
        let marked = buf[STATE] & 1 != 0;
        let mut volume = Volume {
            start,
            end: start + total,
            fat: start + reserved + active * fat_size,
            data: start + tables as u32,
            info: (1..reserved).contains(&info).then_some(start + info),
            copies,
            fat_size,
            sectors_per_cluster,
            clusters,
            root,
            unchecked: false,
            turn: Mutex::new(()),
            links: Mutex::new(Fat {
                changed: FatSector { n: u32::MAX, buf: [0; SECTOR] },
                unsaved: false,
                looked: FatSector { n: u32::MAX, buf: [0; SECTOR] },
                free: None,
                hint: 2,
                in_use: false,
                changed_at: 0,
                saved_at: 0,
            }),
            files: Mutex::new(BTreeMap::new()),
            generation: AtomicU32::new(0),
            searches: Mutex::new(Vec::new()),
            broken: AtomicBool::new(false),
        };
        volume.unchecked = marked || volume.link(1)? & CLEAN == 0;
        if let Some(buf) = volume.read_info() {
            let mut fat = volume.links.lock();
            fat.free = Some(le32(&buf, 488)).filter(|&free| free <= clusters);
            fat.hint = le32(&buf, 492);
        }
        Ok(volume)
    }

    fn cluster_bytes(&self) -> u32 {
        self.sectors_per_cluster * SECTOR as u32
    }

    fn valid(&self, cluster: u32) -> bool {
        cluster >= 2 && cluster - 2 < self.clusters
    }

    fn sector_of(&self, cluster: u32) -> u32 {
        self.data + (cluster - 2) * self.sectors_per_cluster
    }

    /// Every write to the card. None may fall outside the volume, and none
    /// follows one that failed.
    fn put(&self, sector: u32, buf: &[u8]) -> KResult<()> {
        let sectors = (buf.len() / SECTOR) as u32;
        if sector < self.start || sector + sectors > self.end {
            return Err(KError::Corrupt);
        }
        if self.broken.load(Relaxed) {
            return Err(KError::IoError);
        }
        sd::write(sector, buf).inspect_err(|_| {
            self.broken.store(true, Relaxed);
            println!("sd: a write failed; /sd can only be read now");
        })
    }

    /// Change part of a sector.
    fn patch(&self, sector: u32, change: impl FnOnce(&mut [u8; SECTOR])) -> KResult<()> {
        let mut buf = [0; SECTOR];
        sd::read(sector, &mut buf)?;
        change(&mut buf);
        self.put(sector, &buf)
    }

    /// What the FAT has for a cluster. The top four bits are reserved.
    fn link(&self, cluster: u32) -> KResult<u32> {
        let mut fat = self.links.lock();
        let (n, at) = (cluster / 128, (cluster % 128 * 4) as usize);
        if fat.changed.n == n {
            return Ok(le32(&fat.changed.buf, at) & LAST);
        }
        if fat.looked.n != n {
            fat.looked.n = u32::MAX;
            sd::read(self.fat + n, &mut fat.looked.buf)?;
            fat.looked.n = n;
        }
        Ok(le32(&fat.looked.buf, at) & LAST)
    }

    fn set_link(&self, cluster: u32, value: u32) -> KResult<()> {
        let mut fat = self.links.lock();
        let (n, at) = (cluster / 128, (cluster % 128 * 4) as usize);
        if fat.changed.n != n {
            self.save_links(&mut fat)?;
            fat.changed.n = u32::MAX;
            sd::read(self.fat + n, &mut fat.changed.buf)?;
            fat.changed.n = n;
        }
        if fat.looked.n == n {
            fat.looked.n = u32::MAX;
        }
        let value = value & LAST | le32(&fat.changed.buf, at) & !LAST;
        fat.changed.buf[at..at + 4].copy_from_slice(&value.to_le_bytes());
        fat.unsaved = true;
        Ok(())
    }

    /// The first copy last: it is the one that counts.
    fn save_links(&self, fat: &mut Fat) -> KResult<()> {
        if fat.unsaved {
            for copy in (0..self.copies).rev() {
                self.put(self.fat + copy * self.fat_size + fat.changed.n, &fat.changed.buf)?;
            }
            fat.unsaved = false;
        }
        Ok(())
    }

    fn save_fat(&self) -> KResult<()> {
        self.save_links(&mut self.links.lock())
    }

    /// The cluster after this one; `None` at a chain's end. A link to a free
    /// or absent cluster is damage, not an end.
    fn next(&self, cluster: u32) -> KResult<Option<u32>> {
        if !self.valid(cluster) {
            return Err(KError::Corrupt);
        }
        match self.link(cluster)? {
            CHAIN_END.. => Ok(None),
            next if self.valid(next) => Ok(Some(next)),
            _ => Err(KError::Corrupt),
        }
    }

    /// A free cluster, now a chain of its own.
    fn allocate(&self) -> KResult<u32> {
        let hint = self.links.lock().hint;
        let first = if self.valid(hint) { hint - 2 } else { 0 };
        for i in 0..self.clusters {
            let cluster = 2 + (first + i) % self.clusters;
            if self.link(cluster)? == 0 {
                self.set_link(cluster, LAST)?;
                let mut fat = self.links.lock();
                fat.hint = cluster + 1;
                fat.free = fat.free.map(|free| free.saturating_sub(1));
                return Ok(cluster);
            }
        }
        Err(KError::NoSpace)
    }

    /// Free a chain that nothing on the card names any more.
    fn free(&self, first: u32) -> KResult<()> {
        let mut cluster = Some(first);
        while let Some(this) = cluster {
            cluster = self.next(this)?;     // a loop comes back to a free one
            self.set_link(this, 0)?;
            let mut fat = self.links.lock();
            fat.free = fat.free.map(|free| (free + 1).min(self.clusters));
        }
        Ok(())
    }

    /// The chain's cluster number `index`. `place`, one known already, saves
    /// walking to it.
    fn cluster_at(&self, first: u32, index: u32, place: &mut Place) -> KResult<Option<u32>> {
        let (mut at, mut cluster) = match *place {
            Some(known) if known.0 <= index => known,
            _ => (0, first),
        };
        if !self.valid(cluster) {
            return Err(KError::Corrupt);
        }
        while at < index {
            match self.next(cluster)? {
                Some(next) => (at, cluster) = (at + 1, next),
                None => return Ok(None),
            }
        }
        *place = Some((at, cluster));
        Ok(Some(cluster))
    }

    /// Where byte `off` of a chain is, as a sector and a byte in it, and how
    /// many of `len` bytes follow it on the card. `None` past the chain's end.
    fn run(&self, first: u32, off: u64, len: usize, place: &mut Place) -> KResult<Option<(u32, usize, usize)>> {
        let bytes = self.cluster_bytes() as usize;
        let mut index = (off / bytes as u64) as u32;
        let Some(from) = self.cluster_at(first, index, place)? else { return Ok(None) };
        let within = (off % bytes as u64) as usize;
        let (mut cluster, mut here) = (from, bytes - within);
        while here < len {
            match self.next(cluster)? {
                Some(next) if next == cluster + 1 => {
                    (index, cluster) = (index + 1, next);
                    here += bytes;
                }
                _ => break,
            }
        }
        *place = Some((index, cluster));
        Ok(Some((self.sector_of(from) + (within / SECTOR) as u32, within % SECTOR, here.min(len))))
    }

    /// Fill `buf` from byte `off` of the chain at `first`. Returns less than
    /// asked only where the chain ends.
    fn read(&self, first: u32, off: u32, buf: &mut [u8], place: &mut Place) -> KResult<usize> {
        let mut done = 0;
        while done < buf.len() {
            let Some((sector, skip, n)) = self.run(first, off as u64 + done as u64, buf.len() - done, place)? else {
                break;
            };
            read_bytes(sector, skip, &mut buf[done..done + n])?;
            done += n;
        }
        Ok(done)
    }

    /// The same for writing, to a chain that is long enough.
    fn write(&self, first: u32, off: u32, buf: &[u8], place: &mut Place) -> KResult<()> {
        let mut done = 0;
        while done < buf.len() {
            let at = off as u64 + done as u64;
            let (sector, skip, n) = self.run(first, at, buf.len() - done, place)?.ok_or(KError::Corrupt)?;
            self.write_bytes(sector, skip, &buf[done..done + n])?;
            done += n;
        }
        Ok(())
    }

    fn write_bytes(&self, mut sector: u32, skip: usize, mut buf: &[u8]) -> KResult<()> {
        if skip != 0 {
            let n = (SECTOR - skip).min(buf.len());
            self.patch(sector, |s| s[skip..skip + n].copy_from_slice(&buf[..n]))?;
            sector += 1;
            buf = &buf[n..];
        }
        let (whole, tail) = buf.split_at(buf.len() / SECTOR * SECTOR);
        if !whole.is_empty() {
            self.put(sector, whole)?;
        }
        if !tail.is_empty() {
            let sector = sector + (whole.len() / SECTOR) as u32;
            self.patch(sector, |s| s[..tail.len()].copy_from_slice(tail))?;
        }
        Ok(())
    }

    /// FSInfo, if there is one. What it says is a hint, and may be unset.
    fn read_info(&self) -> Option<[u8; SECTOR]> {
        let mut buf = [0; SECTOR];
        sd::read(self.info?, &mut buf).ok()?;
        (le32(&buf, 0) == 0x4161_5252 && le32(&buf, 484) == 0x6141_7272).then_some(buf)
    }

    /// Before any change: have the card say that the volume is in use.
    fn begin(&self) -> KResult<()> {
        if self.broken.load(Relaxed) {
            return Err(KError::IoError);
        }
        let now = uptime_ms();
        {
            let mut fat = self.links.lock();
            fat.changed_at = now;
            if fat.in_use {
                return Ok(());
            }
            fat.in_use = true;
            fat.saved_at = now;
        }
        if !self.unchecked {
            self.patch(self.start, |s| s[STATE] |= 1)?;
            self.set_link(1, self.link(1)? & !CLEAN)?;
            self.save_fat()?;
        }
        Ok(())
    }

    /// Store every open file as it is now.
    fn save_files(&self) -> KResult<()> {
        let open: Vec<_> = self.files.lock().values().filter_map(Weak::upgrade).collect();
        for node in open {
            self.save(&mut node.state.lock())?;
        }
        self.save_fat()?;
        self.links.lock().saved_at = uptime_ms();
        Ok(())
    }

    /// Store everything, and have the card say so.
    fn settle(&self) -> KResult<()> {
        if !self.links.lock().in_use {
            return Ok(());
        }
        self.save_files()?;
        if let (Some(sector), Some(mut buf)) = (self.info, self.read_info()) {
            let (free, hint) = {
                let fat = self.links.lock();
                (fat.free.unwrap_or(u32::MAX), fat.hint)
            };
            buf[488..492].copy_from_slice(&free.to_le_bytes());
            buf[492..496].copy_from_slice(&hint.to_le_bytes());
            self.put(sector, &buf)?;
        }
        if !self.unchecked {
            self.set_link(1, self.link(1)? | CLEAN)?;
            self.save_fat()?;
            self.patch(self.start, |s| s[STATE] &= !1)?;
        }
        self.links.lock().in_use = false;
        Ok(())
    }

    /// A file's new data, to clusters it has already.
    fn save_data(&self, file: &mut State) -> KResult<()> {
        if !file.waiting.is_empty() {
            self.write(file.first, file.waiting_at, &file.waiting, &mut file.place)?;
            file.waiting.clear();
        }
        Ok(())
    }

    /// A file's data, the FAT that holds it, and then its entry.
    fn save(&self, file: &mut State) -> KResult<()> {
        if file.unsaved {
            self.save_data(file)?;
            self.save_entry(file)?;
            file.unsaved = false;
        }
        Ok(())
    }

    fn save_entry(&self, file: &State) -> KResult<()> {
        self.save_fat()?;
        let (dir, slot) = file.home;
        self.edit(dir, slot..slot + 1, false, |_, e| {
            set_cluster(e, file.first);
            e[28..32].copy_from_slice(&file.size.to_le_bytes());
            e[22..26].copy_from_slice(&fat_time(file.mtime));
            e[11] |= ATTR_ARCHIVE;
        })
    }

    /// Give a file clusters for `size` bytes, or leave it as it was.
    fn grow(&self, file: &mut State, size: u32) -> KResult<()> {
        let wanted = size.div_ceil(self.cluster_bytes());
        if file.last.is_none() && file.first != 0 {
            let (mut at, mut cluster) = file.place.unwrap_or((0, file.first));
            while let Some(next) = self.next(cluster)? {
                (at, cluster) = (at + 1, next);
                if at >= self.clusters {
                    return Err(KError::Corrupt);
                }
            }
            file.last = Some((at, cluster));
        }
        while file.last.map_or(0, |(at, _)| at + 1) < wanted {
            let cluster = match self.allocate() {
                Ok(cluster) => cluster,
                Err(e) => {
                    self.shorten(file)?;
                    return Err(e);
                }
            };
            match file.last {
                Some((at, last)) => {
                    self.set_link(last, cluster)?;
                    file.last = Some((at + 1, cluster));
                }
                None => (file.first, file.last) = (cluster, Some((0, cluster))),
            }
        }
        Ok(())
    }

    /// Free what a file has past its size.
    fn shorten(&self, file: &mut State) -> KResult<()> {
        let keep = file.size.div_ceil(self.cluster_bytes());
        (file.place, file.last) = (None, None);
        if keep == 0 {
            let first = core::mem::take(&mut file.first);
            return if first != 0 { self.free(first) } else { Ok(()) };
        }
        let last = self.cluster_at(file.first, keep - 1, &mut None)?.ok_or(KError::Corrupt)?;
        if let Some(rest) = self.next(last)? {
            self.set_link(last, LAST)?;
            self.free(rest)?;
        }
        Ok(())
    }

    /// Change a directory's entries, a sector at a time.
    fn edit(&self, dir: u32, slots: Range<u32>, backwards: bool, mut change: impl FnMut(u32, &mut [u8])) -> KResult<()> {
        self.generation.store(self.generation.load(Relaxed).wrapping_add(1), Relaxed);
        let (from, to) = (slots.start / PER_SECTOR, (slots.end - 1) / PER_SECTOR);
        for i in from..=to {
            let n = if backwards { to - (i - from) } else { i };
            let off = n as u64 * SECTOR as u64;
            let (sector, ..) = self.run(dir, off, SECTOR, &mut None)?.ok_or(KError::Corrupt)?;
            self.patch(sector, |s| {
                for (slot, e) in (n * PER_SECTOR..).zip(s.chunks_exact_mut(ENTRY)) {
                    if slots.contains(&slot) {
                        change(slot, e);
                    }
                }
            })?;
        }
        Ok(())
    }

    /// An empty directory cluster. It is written before anything links to it.
    fn new_directory_cluster(&self) -> KResult<u32> {
        let cluster = self.allocate()?;
        self.put(self.sector_of(cluster), &vec![0; self.cluster_bytes() as usize])?;
        Ok(cluster)
    }

    /// Add entries to a directory, together and in this order: the last is the
    /// one that names something. Returns its slot.
    fn add(&self, dir: u32, entries: &[[u8; ENTRY]]) -> KResult<u32> {
        let mut scan = Scan::new(dir);
        let (mut slot, mut run, mut ended) = (0, 0, false);
        while run < entries.len() {
            if slot >= MOST_ENTRIES {
                return Err(KError::NoSpace);
            }
            let Some(e) = scan.entry(self, slot)? else {
                let (_, last) = scan.place.ok_or(KError::Corrupt)?;
                let cluster = self.new_directory_cluster()?;
                self.set_link(last, cluster)?;
                continue;
            };
            ended |= e[0] == END;
            run = if ended || e[0] == FREE { run + 1 } else { 0 };
            slot += 1;
        }
        // What follows the end need not be empty, and must be before it moves.
        if ended && slot < MOST_ENTRIES && scan.entry(self, slot)?.is_some_and(|e| e[0] != END) {
            self.edit(dir, slot..slot + 1, false, |_, e| e.fill(0))?;
        }
        self.save_fat()?;
        let from = slot - entries.len() as u32;
        self.edit(dir, from..slot, false, |slot, e| e.copy_from_slice(&entries[(slot - from) as usize]))?;
        Ok(slot - 1)
    }

    /// Take a name away, its long parts too.
    fn erase(&self, dir: u32, found: &Found) -> KResult<()> {
        self.edit(dir, found.run..found.slot + 1, true, |_, e| e[0] = FREE)
    }

    /// By the long name or the short one, whatever the case, as on a PC.
    ///
    /// The search starts at the entry found last in this directory and goes
    /// round, so names asked for in the directory's order are each found at
    /// once, and not after all that come before them.
    fn find(&self, dir: u32, name: &str) -> KResult<Option<Found>> {
        let generation = self.generation.load(Relaxed);
        let known = {
            let mut searches = self.searches.lock();
            searches.retain(|(of, _)| *of == generation);
            searches.iter().position(|(_, scan)| scan.first == dir).map(|i| searches.remove(i).1)
        };
        let mut scan = known.unwrap_or_else(|| Scan::new(dir));
        let from = scan.slot;
        let found = self.find_from(&mut scan, name)?;
        scan.slot = found.as_ref().map_or(from, |found| found.run);
        let mut searches = self.searches.lock();
        if searches.len() >= MOST_SEARCHES {
            searches.remove(0);
        }
        searches.push((generation, scan));
        Ok(found)
    }

    /// From where `scan` is to the end, and from the start to there.
    fn find_from(&self, scan: &mut Scan, name: &str) -> KResult<Option<Found>> {
        let lower = |s: &str| s.chars().flat_map(char::to_lowercase).collect::<String>();
        let wanted = lower(name);
        let from = scan.slot;
        for end in [MOST_ENTRIES, from] {
            while scan.slot < end {
                let Some(found) = scan.next(self)? else { break };
                if lower(&found.name) == wanted || lower(&short_name(&found.raw)) == wanted {
                    return Ok(Some(found));
                }
            }
            scan.slot = 0;
        }
        Ok(None)
    }

    /// The entries for a new name, all but what the last one says.
    fn entries_for(&self, dir: u32, name: &str, but: Option<u32>) -> KResult<Vec<[u8; ENTRY]>> {
        let mut taken = BTreeSet::new();
        let mut scan = Scan::new(dir);
        while let Some(found) = scan.next(self)? {
            if Some(found.slot) != but {
                taken.insert(<[u8; 11]>::try_from(&found.raw[..11]).unwrap());
            }
        }
        name_entries(name, &taken)
    }

    /// The file's own `Node`, if something has it.
    fn in_use(&self, home: (u32, u32)) -> Option<Arc<Node>> {
        self.files.lock().get(&home).and_then(Weak::upgrade)
    }
}

/// Bytes from anywhere in a sector on, through a buffer only where they do
/// not fill one.
fn read_bytes(mut sector: u32, skip: usize, mut buf: &mut [u8]) -> KResult<()> {
    let mut part = [0; SECTOR];
    if skip != 0 {
        let n = (SECTOR - skip).min(buf.len());
        sd::read(sector, &mut part)?;
        buf[..n].copy_from_slice(&part[skip..skip + n]);
        sector += 1;
        buf = &mut buf[n..];
    }
    let whole = buf.len() / SECTOR;
    let (sectors, tail) = buf.split_at_mut(whole * SECTOR);
    if whole != 0 {
        sd::read(sector, sectors)?;
    }
    if !tail.is_empty() {
        sd::read(sector + whole as u32, &mut part)?;
        tail.copy_from_slice(&part[..tail.len()]);
    }
    Ok(())
}

fn set_cluster(e: &mut [u8], cluster: u32) {
    e[20..22].copy_from_slice(&((cluster >> 16) as u16).to_le_bytes());
    e[26..28].copy_from_slice(&(cluster as u16).to_le_bytes());
}

/// A directory entry that names something.
struct Found {
    name: String,
    raw: [u8; ENTRY],
    /// Which entry of the directory it is, and where its long name starts.
    slot: u32,
    run: u32,
}

impl Found {
    fn directory(&self) -> bool {
        self.raw[11] & ATTR_DIRECTORY != 0
    }

    fn cluster(&self) -> u32 {
        (le16(&self.raw, 20) << 16 | le16(&self.raw, 26)) & LAST
    }

    fn size(&self) -> u32 {
        if self.directory() { 0 } else { le32(&self.raw, 28) }
    }

    fn mtime(&self) -> u64 {
        unix_time(le16(&self.raw, 24), le16(&self.raw, 22))
    }

    fn meta(&self, dir: u32) -> StatMeta {
        meta(self.raw[11], (dir, self.slot), self.size(), self.mtime())
    }
}

/// Where a long name's entry keeps its 13 units.
fn unit_places() -> impl Iterator<Item = usize> {
    (1..11).step_by(2).chain((14..26).step_by(2)).chain([28, 30])
}

/// What ties a long name to its short one.
fn checksum(short: &[u8]) -> u8 {
    short.iter().fold(0, |sum, &b| sum.rotate_right(1).wrapping_add(b))
}

/// The parts of a long name, which come before the entry they name, last
/// part first.
struct LongName {
    units: [u16; 20 * 13],
    /// The part expected next, and the short name's checksum they all carry.
    next: u8,
    sum: u8,
    /// The slot of the first.
    slot: u32,
}

impl LongName {
    const NONE: LongName = LongName { units: [0; 20 * 13], next: 0xff, sum: 0, slot: 0 };

    fn push(&mut self, e: &[u8], slot: u32) {
        let part = e[0] & 0x3f;
        if e[0] & 0x40 != 0 && (1..=20).contains(&part) {
            *self = LongName { next: part, sum: e[13], slot, ..LongName::NONE };
        }
        if part == 0 || part != self.next || e[13] != self.sum {
            *self = LongName::NONE;
            return;
        }
        self.next = part - 1;
        let units = &mut self.units[(part as usize - 1) * 13..][..13];
        for (unit, at) in units.iter_mut().zip(unit_places()) {
            *unit = le16(e, at) as u16;
        }
    }

    /// The name, if every part came and they belong to the short entry `e`.
    fn finish(&self, e: &[u8]) -> Option<String> {
        if self.next != 0 || self.sum != checksum(&e[..11]) {
            return None;
        }
        let units = self.units.iter().copied().take_while(|&u| u != 0);
        let name: String = char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect();
        Some(name).filter(|name| !name.is_empty())
    }
}

/// `NAME.EXT` of an entry. Byte 12 says which halves are shown in lower case.
fn short_name(e: &[u8]) -> String {
    let mut name = String::new();
    let mut add = |bytes: &[u8], lower: bool| {
        for &b in bytes.iter().take_while(|&&b| b != b' ') {
            let c = if b < 0x80 { b as char } else { '?' };     // some code page's
            name.push(if lower { c.to_ascii_lowercase() } else { c });
        }
    };
    add(&e[..8], e[12] & 0x08 != 0);
    if e[8] != b' ' {
        add(b".", false);
        add(&e[8..11], e[12] & 0x10 != 0);
    }
    name
}

/// The entries that name something: the parts of the long name, if it needs
/// one, and the short entry, with only its name set.
fn name_entries(name: &str, taken: &BTreeSet<[u8; 11]>) -> KResult<Vec<[u8; ENTRY]>> {
    let units: Vec<u16> = name.encode_utf16().collect();
    let refused = |c: char| c < ' ' || c == '\x7f' || "\"*/:<>?\\|".contains(c);
    if units.is_empty() || name.contains(refused) || name.ends_with(['.', ' ']) {
        return Err(KError::InvalidArgument);
    }
    if units.len() > 255 {
        return Err(KError::NameTooLong);
    }
    let (base, extension) = match name.rfind('.') {
        Some(dot) if dot > 0 => (&name[..dot], &name[dot + 1..]),
        _ => (name, ""),
    };
    // Whether the short name says it all, and each half as it keeps them.
    let mut exact = base.len() <= 8 && extension.len() <= 3;
    let mut half = |text: &str| {
        let mut short = Vec::new();
        for c in text.chars() {
            if c.is_ascii_alphanumeric() || "$%'-_@~`!(){}^#&".contains(c) {
                short.push(c.to_ascii_uppercase() as u8);
            } else {
                exact = false;
                if c != ' ' && c != '.' {
                    short.push(b'_');
                }
            }
        }
        let (upper, lower) = (|c: char| c.is_ascii_uppercase(), |c: char| c.is_ascii_lowercase());
        exact &= !(text.contains(upper) && text.contains(lower));
        (short, text.contains(lower))
    };
    let ((base, base_lower), (extension, extension_lower)) = (half(base), half(extension));
    let mut short = [0; ENTRY];
    short[..11].fill(b' ');
    for (to, from) in short[8..11].iter_mut().zip(extension) {
        *to = from;
    }
    // Names of devices to some systems, whatever follows the dot.
    let device = matches!(&base[..], b"CON" | b"PRN" | b"AUX" | b"NUL")
        || base.len() == 4 && (base.starts_with(b"COM") || base.starts_with(b"LPT")) && base[3].is_ascii_digit();
    if exact && !device {
        short[..base.len()].copy_from_slice(&base);
        short[12] = (base_lower as u8) << 3 | (extension_lower as u8) << 4;
        if !taken.contains(&short[..11]) {
            return Ok(vec![short]);
        }
        short[12] = 0;
    }
    for n in 1..=MOST_ENTRIES {
        let tail = alloc::format!("~{n}");
        let keep = base.len().min(8 - tail.len());
        short[..8].fill(b' ');
        short[..keep].copy_from_slice(&base[..keep]);
        short[keep..keep + tail.len()].copy_from_slice(tail.as_bytes());
        if !taken.contains(&short[..11]) {
            break;
        }
    }
    // A zero ends the name, unless it fills its last part.
    let parts = units.len().div_ceil(13);
    let mut entries = Vec::with_capacity(parts + 1);
    for (i, part) in units.chunks(13).enumerate().rev() {
        let mut e = [0; ENTRY];
        e[0] = i as u8 + 1 | if i + 1 == parts { 0x40 } else { 0 };
        e[11] = ATTR_LONG_NAME;
        e[13] = checksum(&short[..11]);
        let padded = part.iter().copied().chain([0]).chain([0xffff; 13]);
        for (at, unit) in unit_places().zip(padded) {
            e[at..at + 2].copy_from_slice(&unit.to_le_bytes());
        }
        entries.push(e);
    }
    entries.push(short);
    Ok(entries)
}

/// Seconds since 1970 of a FAT date and time, which have no time zone.
fn unix_time(date: u32, time: u32) -> u64 {
    let (month, day) = (date >> 5 & 0xf, date & 0x1f);
    if !(1..=12).contains(&month) || day == 0 {
        return 0;
    }
    calendar::seconds(Date {
        year: 1980 + (date >> 9), month, day,
        hour: time >> 11, minute: time >> 5 & 0x3f, second: (time & 0x1f) * 2,
    })
}

/// An entry's time and date of a moment; none before 1980, when the clock was
/// not set.
fn fat_time(seconds: u64) -> [u8; 4] {
    let at = calendar::date(seconds);
    if !(1980..2108).contains(&at.year) {
        return [0; 4];
    }
    let time = at.hour << 11 | at.minute << 5 | at.second / 2;
    let date = (at.year - 1980) << 9 | at.month << 5 | at.day;
    (date << 16 | time).to_le_bytes()
}

fn now() -> u64 {
    wall_us() / 1_000_000
}

/// Reads a directory's entries in blocks of 128.
struct Scan {
    first: u32,
    slot: u32,
    place: Place,
    block: u32,
    have: usize,
    buf: Vec<u8>,
}

impl Scan {
    fn new(first: u32) -> Scan {
        Scan { first, slot: 0, place: None, block: u32::MAX, have: 0, buf: vec![0; 128 * ENTRY] }
    }

    /// `None` past the directory's last cluster.
    fn entry(&mut self, volume: &Volume, slot: u32) -> KResult<Option<&[u8]>> {
        let at = slot as usize % 128 * ENTRY;
        if self.block != slot / 128 || at >= self.have {
            self.block = slot / 128;
            self.have = 0;
            self.have = volume.read(self.first, self.block * 128 * ENTRY as u32, &mut self.buf, &mut self.place)?;
        }
        Ok((at < self.have).then(|| &self.buf[at..at + ENTRY]))
    }

    fn next(&mut self, volume: &Volume) -> KResult<Option<Found>> {
        let mut long = LongName::NONE;
        loop {
            let slot = self.slot;
            if slot >= MOST_ENTRIES {
                return Err(KError::Corrupt);    // its chain is a loop
            }
            let Some(e) = self.entry(volume, slot)? else { return Ok(None) };
            if e[0] == END {
                return Ok(None);        // `slot` stays, so the end is found again
            }
            if e[0] == FREE {
                long = LongName::NONE;
            } else if e[11] & 0x3f == ATTR_LONG_NAME {
                long.push(e, slot);
            } else if e[11] & ATTR_VOLUME != 0 || e[0] == b'.' {
                long = LongName::NONE;          // the label, and "." and ".."
            } else {
                let raw = <[u8; ENTRY]>::try_from(e).unwrap();
                self.slot += 1;
                let (name, run) = match long.finish(&raw) {
                    Some(name) => (name, long.slot),
                    None => (short_name(&raw), slot),
                };
                return Ok(Some(Found { name, raw, slot, run }));
            }
            self.slot += 1;
        }
    }
}

/// A file as it is now, which the card may be behind.
struct State {
    /// The directory it is in and its entry there, which only it has: an
    /// empty file has no cluster.
    home: (u32, u32),
    /// Its first cluster, or 0.
    first: u32,
    size: u32,
    mtime: u64,
    /// The cluster used last, and the chain's last one once it is known.
    place: Place,
    last: Place,
    /// New data from `waiting_at` on, for clusters it has.
    waiting: Vec<u8>,
    waiting_at: u32,
    /// Its entry is out of date.
    unsaved: bool,
}

struct Node {
    volume: Arc<Volume>,
    attributes: u8,
    state: Mutex<State>,
    /// Where a listing stopped: the directories' generation, and the index it
    /// would ask for next.
    listing: Mutex<Option<(u32, usize, Scan)>>,
}

impl Node {
    /// What is in use is one `Node`, however often it is looked up.
    fn new(volume: &Arc<Volume>, found: &Found, parent: u32) -> Arc<Node> {
        let home = (parent, found.slot);
        if let Some(node) = volume.in_use(home) {
            return node;
        }
        let node = Node::fresh(volume, found.raw[11], home, found.cluster(), found.size(), found.mtime());
        let mut files = volume.files.lock();
        if files.len() >= 64 {
            files.retain(|_, node| node.strong_count() != 0);
        }
        files.insert(home, Arc::downgrade(&node));
        drop(files);
        node
    }

    fn fresh(volume: &Arc<Volume>, attributes: u8, home: (u32, u32), first: u32, size: u32, mtime: u64) -> Arc<Node> {
        let (waiting, waiting_at) = (Vec::new(), 0);
        Arc::new(Node {
            volume: volume.clone(),
            attributes,
            state: Mutex::new(State {
                home, first, size, mtime, place: None, last: None, waiting, waiting_at, unsaved: false,
            }),
            listing: Mutex::new(None),
        })
    }

    fn directory(&self) -> bool {
        self.attributes & ATTR_DIRECTORY != 0
    }

    /// This directory's first cluster, which it keeps.
    fn entries(&self) -> KResult<u32> {
        if self.directory() { Ok(self.state.lock().first) } else { Err(KError::NotADirectory) }
    }

    /// Put `buf` at `off`, which is not past the end.
    fn put(&self, file: &mut State, off: u32, buf: &[u8]) -> KResult<()> {
        let end = off + buf.len() as u32;
        self.volume.grow(file, end.max(file.size))?;
        let mut done = 0;
        while done < buf.len() {
            let at = off + done as u32;
            if !file.waiting.is_empty() && at != file.waiting_at + file.waiting.len() as u32 {
                self.volume.save_data(file)?;
            }
            if file.waiting.is_empty() {
                file.waiting_at = at;
            }
            let room = (PIECE - at % PIECE) as usize;
            let n = room.min(buf.len() - done);
            file.waiting.extend_from_slice(&buf[done..done + n]);
            done += n;
            (file.size, file.unsaved) = (file.size.max(at + n as u32), true);
            if n == room {
                self.volume.save_data(file)?;
            }
        }
        Ok(())
    }
}

fn meta(attributes: u8, (dir, slot): (u32, u32), size: u32, mtime: u64) -> StatMeta {
    let kind = if attributes & ATTR_DIRECTORY != 0 { InodeKind::Dir } else { InodeKind::File };
    let locked = if attributes & ATTR_READ_ONLY != 0 { 0o222 } else { 0 };
    StatMeta {
        // The entry, as an empty file has no cluster; apart from the RAM's.
        ino: 1 << 48 | (dir as u64) << 16 | slot as u64,
        size: size as u64,
        // The shell runs what it is asked to; FAT keeps no such bit.
        mode: (default_mode(kind) | 0o111) & !locked,
        kind: kind_code(kind),
        nlink: 1,
        uid: 0,
        gid: 0,
        mtime,
    }
}

impl Inode for Node {
    fn kind(&self) -> InodeKind {
        if self.directory() { InodeKind::Dir } else { InodeKind::File }
    }

    fn size(&self) -> u64 {
        self.state.lock().size as u64
    }

    fn inode_key(&self) -> (usize, u64) {
        (Arc::as_ptr(&self.volume) as usize, self.open_identity().unwrap())
    }

    fn meta(&self) -> StatMeta {
        let state = self.state.lock();
        meta(self.attributes, state.home, state.size, state.mtime)
    }

    fn open_identity(&self) -> Option<u64> {
        let (dir, slot) = self.state.lock().home;
        Some((dir as u64) << 32 | slot as u64)
    }

    /// Nothing else has the file open: store it.
    fn on_close(&self) -> KResult<()> {
        let _turn = self.volume.turn.lock();
        let mut file = self.state.lock();
        let saved = self.volume.save(&mut file);
        // What could not be stored is lost, which `close` tells.
        file.waiting = Vec::new();
        file.unsaved = false;
        saved
    }

    fn sync(&self) -> KResult<()> {
        let _turn = self.volume.turn.lock();
        self.volume.settle()
    }

    fn places(&self) -> KResult<Vec<(u32, u32)>> {
        if self.directory() {
            return Err(KError::IsADirectory);
        }
        let _turn = self.volume.turn.lock();
        let file = &mut *self.state.lock();
        self.volume.save_data(file)?;
        let (size, mut at, mut place) = (file.size as usize, 0, None);
        let mut places = Vec::new();
        while at < size {
            let (sector, _, n) = self.volume.run(file.first, at as u64, size - at, &mut place)?.ok_or(KError::Corrupt)?;
            places.push((sector, n.div_ceil(SECTOR) as u32));
            at += n;
        }
        Ok(places)
    }

    fn read_at(&self, off: u64, buf: &mut [u8]) -> KResult<usize> {
        if self.directory() {
            return Err(KError::IsADirectory);
        }
        let _turn = self.volume.turn.lock();
        let file = &mut *self.state.lock();
        if off >= file.size as u64 {
            return Ok(0);
        }
        self.volume.save_data(file)?;
        let n = buf.len().min((file.size as u64 - off) as usize);
        let got = self.volume.read(file.first, off as u32, &mut buf[..n], &mut file.place)?;
        // A chain shorter than the file's size: say so once past what is there.
        if got == 0 && n != 0 { Err(KError::Corrupt) } else { Ok(got) }
    }

    fn write_at(&self, off: u64, buf: &[u8]) -> KResult<usize> {
        if self.directory() {
            return Err(KError::IsADirectory);
        }
        if buf.is_empty() {
            return Ok(0);
        }
        // FAT's sizes are 32 bits.
        if off + buf.len() as u64 > u32::MAX as u64 {
            return Err(KError::NoSpace);
        }
        let _turn = self.volume.turn.lock();
        let file = &mut *self.state.lock();
        let off = off as u32;
        if off > file.size && off - file.size > MOST_GAP {
            return Err(KError::NotSupported);
        }
        self.volume.begin()?;
        file.mtime = now();
        while file.size < off {
            let n = (off - file.size).min(4096) as usize;
            self.put(file, file.size, &[0; 4096][..n])?;
        }
        self.put(file, off, buf)?;
        Ok(buf.len())
    }

    /// To nothing, or not at all.
    fn truncate(&self, len: u64) -> KResult<()> {
        if self.directory() {
            return Err(KError::IsADirectory);
        }
        let _turn = self.volume.turn.lock();
        let file = &mut *self.state.lock();
        if len == file.size as u64 {
            return Ok(());
        }
        if len != 0 {
            return Err(KError::NotSupported);
        }
        self.volume.begin()?;
        let first = file.first;
        (file.first, file.size, file.mtime) = (0, 0, now());
        (file.place, file.last, file.unsaved) = (None, None, false);
        file.waiting.clear();
        self.volume.save_entry(file)?;
        if first != 0 { self.volume.free(first) } else { Ok(()) }
    }

    fn create(&self, name: &str, kind: InodeKind) -> KResult<Arc<dyn Inode>> {
        let volume = &self.volume;
        let dir = self.entries()?;
        if !matches!(kind, InodeKind::File | InodeKind::Dir) {
            return Err(KError::NotSupported);
        }
        let _turn = volume.turn.lock();
        if volume.find(dir, name)?.is_some() {
            return Err(KError::AlreadyExists);
        }
        let mut entries = volume.entries_for(dir, name, None)?;
        volume.begin()?;
        let entry = entries.last_mut().unwrap();
        let time = fat_time(now());
        entry[14..18].copy_from_slice(&time);
        entry[18..20].copy_from_slice(&time[2..]);
        entry[22..26].copy_from_slice(&time);
        entry[11] = ATTR_ARCHIVE;
        let mut cluster = 0;
        if kind == InodeKind::Dir {
            cluster = volume.new_directory_cluster()?;
            entry[11] = ATTR_DIRECTORY;
            set_cluster(entry, cluster);
            let (mut this, mut parent) = (*entry, *entry);
            this[..11].copy_from_slice(b".          ");
            parent[..11].copy_from_slice(b"..         ");
            this[12] = 0;
            parent[12] = 0;
            set_cluster(&mut parent, if dir == volume.root { 0 } else { dir });
            volume.edit(cluster, 0..2, false, |slot, e| e.copy_from_slice([&this, &parent][slot as usize]))?;
        }
        let raw = *entry;
        let slot = match volume.add(dir, &entries) {
            Ok(slot) => slot,
            Err(e) => {
                if cluster != 0 {
                    volume.free(cluster)?;
                }
                return Err(e);
            }
        };
        let found = Found { name: String::new(), raw, slot, run: slot };
        volume.files.lock().remove(&(dir, slot));
        Ok(unsize!(Node::new(volume, &found, dir) => dyn Inode))
    }

    /// The new name is there before the old one goes. If it is a file's, that
    /// file is replaced in one write.
    fn rename_child(&self, old: &str, new: &str) -> KResult<()> {
        let volume = &self.volume;
        let dir = self.entries()?;
        let _turn = volume.turn.lock();
        let mut from = volume.find(dir, old)?.ok_or(KError::NotFound)?;
        if from.name == new {
            return Ok(());
        }
        let target = volume.find(dir, new)?;
        let open = volume.in_use((dir, from.slot));
        let replaced = match &target {
            Some(to) if to.slot != from.slot => {
                if to.directory() || from.directory() {
                    return Err(KError::AlreadyExists);
                }
                if volume.in_use((dir, to.slot)).is_some() {
                    return Err(KError::Busy);
                }
                Some(to)
            }
            _ => None,
        };
        // Just another case: the old short name may stay.
        let but = target.as_ref().filter(|to| to.slot == from.slot).map(|to| to.slot);
        let entries = if replaced.is_none() { volume.entries_for(dir, new, but)? } else { Vec::new() };
        volume.begin()?;
        if let Some(node) = &open {
            volume.save(&mut node.state.lock())?;
            from = volume.find(dir, old)?.ok_or(KError::Corrupt)?;
        }
        volume.save_fat()?;
        let slot = match replaced {
            Some(to) => {
                volume.edit(dir, to.slot..to.slot + 1, false, |_, e| {
                    e[11] = from.raw[11];
                    e[13..].copy_from_slice(&from.raw[13..]);
                })?;
                to.slot
            }
            None => {
                let mut entries = entries;
                let entry = entries.last_mut().unwrap();
                entry[11] = from.raw[11];
                entry[13..].copy_from_slice(&from.raw[13..]);
                volume.add(dir, &entries)?
            }
        };
        volume.erase(dir, &from)?;
        {
            let mut files = volume.files.lock();
            files.remove(&(dir, from.slot));
            files.remove(&(dir, slot));
            if let Some(node) = &open {
                node.state.lock().home = (dir, slot);
                files.insert((dir, slot), Arc::downgrade(node));
            }
        }
        match replaced {
            Some(to) if to.cluster() != 0 => volume.free(to.cluster()),
            _ => Ok(()),
        }
    }

    /// A file nothing has open, or an empty directory that is mounted nowhere.
    fn unlink(&self, name: &str) -> KResult<()> {
        let volume = &self.volume;
        let dir = self.entries()?;
        let _turn = volume.turn.lock();
        let found = volume.find(dir, name)?.ok_or(KError::NotFound)?;
        let full = found.directory() && Scan::new(found.cluster()).next(volume)?.is_some();
        if full || volume.in_use((dir, found.slot)).is_some() {
            return Err(KError::Busy);
        }
        volume.begin()?;
        volume.erase(dir, &found)?;
        volume.files.lock().remove(&(dir, found.slot));
        if found.cluster() != 0 { volume.free(found.cluster()) } else { Ok(()) }
    }

    fn rmdir(&self, name: &str) -> KResult<()> {
        if self.lookup(name)?.kind() != InodeKind::Dir {
            return Err(KError::NotADirectory);
        }
        self.unlink(name)
    }

    fn readdir(&self, index: usize) -> KResult<Option<DirEntry>> {
        let dir = self.entries()?;
        let _turn = self.volume.turn.lock();
        let mut listing = self.listing.lock();
        let generation = self.volume.generation.load(Relaxed);
        let (mut at, mut scan) = match listing.take() {
            Some((of, at, scan)) if of == generation && at <= index => (at, scan),
            _ => (0, Scan::new(dir)),
        };
        loop {
            let Some(found) = scan.next(&self.volume)? else { return Ok(None) };
            at += 1;
            if at > index {
                *listing = Some((generation, at, scan));
                // The card may be behind on a file in use.
                let meta = match self.volume.in_use((dir, found.slot)) {
                    Some(node) => node.meta(),
                    None => found.meta(dir),
                };
                return Ok(Some(DirEntry {
                    kind: if found.directory() { InodeKind::Dir } else { InodeKind::File },
                    ino: meta.ino,
                    name: found.name,
                    meta: Some(meta),
                }));
            }
        }
    }

    fn lookup(&self, name: &str) -> KResult<Arc<dyn Inode>> {
        let dir = self.entries()?;
        let _turn = self.volume.turn.lock();
        let found = self.volume.find(dir, name)?.ok_or(KError::NotFound)?;
        Ok(unsize!(Node::new(&self.volume, &found, dir) => dyn Inode))
    }
}

pub struct Fat32(Arc<Volume>);

impl Fat32 {
    /// The FAT32 volume on the card, which must be started.
    pub fn open() -> KResult<Arc<Fat32>> {
        Ok(Arc::new(Fat32(Arc::new(Volume::open()?))))
    }

    /// Whether it was in use when it was opened, by something that never said
    /// it had finished.
    pub fn unchecked(&self) -> bool {
        self.0.unchecked
    }

    /// To be called a few times a second.
    pub fn tick(&self) {
        let volume = &self.0;
        let _turn = volume.turn.lock();
        let (in_use, changed_at, saved_at) = {
            let fat = volume.links.lock();
            (fat.in_use, fat.changed_at, fat.saved_at)
        };
        if !in_use || volume.broken.load(Relaxed) {
            return;
        }
        let now = uptime_ms();
        let result = if now - changed_at >= 1000 {
            volume.settle()
        } else if now - saved_at >= 5000 {
            volume.save_files()
        } else {
            Ok(())
        };
        if let Err(e) = result {
            volume.broken.store(true, Relaxed);
            println!("sd: storing changes failed ({e:?}); /sd can only be read now");
        }
    }
}

impl FileSystem for Fat32 {
    fn name(&self) -> &str {
        "fat32"
    }

    fn root(&self) -> Arc<dyn Inode> {
        unsize!(Node::fresh(&self.0, ATTR_DIRECTORY, (0, 0), self.0.root, 0, 0) => dyn Inode)
    }

    fn sync(&self) -> KResult<()> {
        let _turn = self.0.turn.lock();
        self.0.settle()
    }

    /// All in use, if the volume does not say.
    fn stat(&self) -> FsStat {
        let bytes = self.0.cluster_bytes();
        let free = self.0.links.lock().free.unwrap_or(0);
        FsStat {
            total_bytes: self.0.clusters as u64 * bytes as u64,
            used_bytes: (self.0.clusters - free) as u64 * bytes as u64,
            block_size: bytes,
        }
    }
}
