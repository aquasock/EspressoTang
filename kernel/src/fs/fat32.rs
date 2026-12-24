//! FAT32 on the SD card, read-only.
//!
//! From EspressoWatch's `fat32.rs`: its rules for names and for damaged
//! volumes, without its writing. Reads go to the card in runs of sectors, and
//! one FAT sector is kept, which holds 128 links of a chain.

use alloc::vec;

use crate::arch::sync::Mutex;
use crate::prelude::*;
use crate::sd::{self, SECTOR};
use crate::vfs::inode::{
    default_mode, kind_code, DirEntry, FileSystem, FsStat, Inode, InodeKind, StatMeta,
};

const ENTRY: usize = 32;
/// FAT's own limit on a directory: 2 MiB of entries.
const MOST_ENTRIES: u32 = 65536;

const ATTR_VOLUME: u8 = 0x08;
const ATTR_DIRECTORY: u8 = 0x10;
const ATTR_LONG_NAME: u8 = 0x0f;

const FREE: u8 = 0xe5;
const END: u8 = 0;

/// The first value that ends a chain.
const CHAIN_END: u32 = 0x0fff_fff8;

fn le16(b: &[u8], at: usize) -> u32 {
    u16::from_le_bytes([b[at], b[at + 1]]) as u32
}

fn le32(b: &[u8], at: usize) -> u32 {
    le16(b, at) | le16(b, at + 2) << 16
}

fn signed(sector: &[u8]) -> bool {
    le16(sector, 510) == 0xaa55
}

struct Volume {
    /// The first sector of the FAT in use, of cluster 2, and of FSInfo.
    fat: u32,
    data: u32,
    info: Option<u32>,
    sectors_per_cluster: u32,
    clusters: u32,
    root: u32,
    /// The FAT sector read last, by its number in the FAT.
    cache: Mutex<(u32, [u8; SECTOR])>,
}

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
        let active = if flags & 0x80 != 0 { flags & 0xf } else { 0 };
        let clusters = ((total - tables as u32) / sectors_per_cluster)
            .min(fat_size.saturating_mul(128).saturating_sub(2));
        let root = le32(&buf, 44);
        if active >= fats || !(2..clusters + 2).contains(&root) {
            return Err(KError::Corrupt);
        }
        let info = le16(&buf, 48);
        Ok(Volume {
            fat: start + reserved + active * fat_size,
            data: start + tables as u32,
            info: (1..reserved).contains(&info).then_some(start + info),
            sectors_per_cluster,
            clusters,
            root,
            cache: Mutex::new((u32::MAX, [0; SECTOR])),
        })
    }

    fn cluster_bytes(&self) -> u32 {
        self.sectors_per_cluster * SECTOR as u32
    }

    fn valid(&self, cluster: u32) -> bool {
        cluster >= 2 && cluster - 2 < self.clusters
    }

    /// The cluster after this one; `None` at a chain's end. A link to a free
    /// or absent cluster is damage, not an end.
    fn next(&self, cluster: u32) -> KResult<Option<u32>> {
        if !self.valid(cluster) {
            return Err(KError::Corrupt);
        }
        let mut cache = self.cache.lock();
        if cache.0 != cluster / 128 {
            cache.0 = u32::MAX;
            sd::read(self.fat + cluster / 128, &mut cache.1)?;
            cache.0 = cluster / 128;
        }
        // The top four bits are reserved.
        let next = le32(&cache.1, (cluster % 128 * 4) as usize) & 0x0fff_ffff;
        match next {
            CHAIN_END.. => Ok(None),
            _ if self.valid(next) => Ok(Some(next)),
            _ => Err(KError::Corrupt),
        }
    }

    /// Fill `buf` from byte `off` of the chain at `first`. `place`, the last
    /// cluster visited and its number in the chain, saves walking it again.
    /// Returns less than asked only where the chain ends.
    fn read(&self, first: u32, off: u32, buf: &mut [u8], place: &mut Place) -> KResult<usize> {
        let (mut index, mut cluster) = match *place {
            Some(known) if known.0 <= off / self.cluster_bytes() => known,
            _ => (0, first),
        };
        if !self.valid(cluster) {
            return Err(KError::Corrupt);
        }
        let mut done = 0;
        while done < buf.len() {
            let at = off as u64 + done as u64;
            let wanted = (at / self.cluster_bytes() as u64) as u32;
            while index < wanted {
                match self.next(cluster)? {
                    Some(next) => (index, cluster) = (index + 1, next),
                    None => return Ok(done),
                }
            }
            *place = Some((index, cluster));
            // Clusters that follow each other on the card go in one read.
            let within = (at % self.cluster_bytes() as u64) as usize;
            let mut here = self.cluster_bytes() as usize - within;
            while here < buf.len() - done {
                match self.next(cluster)? {
                    Some(next) if next == cluster + 1 => {
                        (index, cluster) = (index + 1, next);
                        here += self.cluster_bytes() as usize;
                    }
                    _ => break,
                }
            }
            let (from_index, from) = place.unwrap();
            debug_assert_eq!(cluster - from, index - from_index);
            let here = here.min(buf.len() - done);
            let sector = self.data + (from - 2) * self.sectors_per_cluster + (within / SECTOR) as u32;
            read_bytes(sector, within % SECTOR, &mut buf[done..done + here])?;
            done += here;
        }
        Ok(done)
    }

    /// What FSInfo says is free. It is a hint: a volume may leave it unset.
    fn free_clusters(&self) -> Option<u32> {
        let mut buf = [0; SECTOR];
        sd::read(self.info?, &mut buf).ok()?;
        let good = le32(&buf, 0) == 0x4161_5252 && le32(&buf, 484) == 0x6141_7272;
        Some(le32(&buf, 488)).filter(|&free| good && free <= self.clusters)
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

/// A cluster's number in its chain, and the cluster.
type Place = Option<(u32, u32)>;

/// A directory entry that names something.
#[derive(Clone)]
struct Found {
    name: String,
    /// The 8.3 name, which finds the file too.
    short: String,
    directory: bool,
    cluster: u32,
    size: u32,
    mtime: u64,
    /// Which entry of the directory it is.
    slot: u32,
}

/// The parts of a long name, which come before the entry they name, last
/// part first.
struct LongName {
    units: [u16; 20 * 13],
    /// The part expected next, and the short name's checksum they all carry.
    next: u8,
    sum: u8,
}

impl LongName {
    const NONE: LongName = LongName { units: [0; 20 * 13], next: 0xff, sum: 0 };

    fn push(&mut self, e: &[u8]) {
        let part = e[0] & 0x3f;
        if e[0] & 0x40 != 0 && (1..=20).contains(&part) {
            *self = LongName { next: part, sum: e[13], ..LongName::NONE };
        }
        if part == 0 || part != self.next || e[13] != self.sum {
            *self = LongName::NONE;
            return;
        }
        self.next = part - 1;
        let units = &mut self.units[(part as usize - 1) * 13..][..13];
        let places = (1..11).step_by(2).chain((14..26).step_by(2)).chain([28, 30]);
        for (unit, at) in units.iter_mut().zip(places) {
            *unit = le16(e, at) as u16;
        }
    }

    /// The name, if every part came and they belong to the short entry `e`.
    fn finish(&self, e: &[u8]) -> Option<String> {
        let sum = e[..11].iter().fold(0u8, |sum, &b| sum.rotate_right(1).wrapping_add(b));
        if self.next != 0 || self.sum != sum {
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

/// Seconds since 1970 of a FAT date and time, which have no time zone.
fn unix_time(date: u32, time: u32) -> u64 {
    let (year, month, day) = (1980 + (date >> 9), date >> 5 & 0xf, date & 0x1f);
    if !(1..=12).contains(&month) || day == 0 {
        return 0;
    }
    // Days in the months before, in a year that starts in March.
    let (y, m) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + day - 1 - 719_468;
    days as u64 * 86400 + ((time >> 11) * 3600 + (time >> 5 & 0x3f) * 60 + (time & 0x1f) * 2) as u64
}

/// A position in a directory, going forwards.
struct Scan {
    first: u32,
    slot: u32,
    place: Place,
    sector: Vec<u8>,
}

impl Scan {
    fn new(first: u32) -> Scan {
        Scan { first, slot: 0, place: None, sector: vec![0; SECTOR] }
    }

    fn next(&mut self, volume: &Volume) -> KResult<Option<Found>> {
        let mut long = LongName::NONE;
        loop {
            if self.slot >= MOST_ENTRIES {
                return Err(KError::Corrupt);    // its chain is a loop
            }
            let at = self.slot as usize * ENTRY % SECTOR;
            if at == 0 {
                let off = self.slot * ENTRY as u32;
                if volume.read(self.first, off, &mut self.sector, &mut self.place)? == 0 {
                    return Ok(None);
                }
            }
            let e = &self.sector[at..at + ENTRY];
            if e[0] == END {
                return Ok(None);        // `slot` stays, so the end is found again
            }
            let slot = self.slot;
            self.slot += 1;
            if e[0] == FREE {
                long = LongName::NONE;
            } else if e[11] & 0x3f == ATTR_LONG_NAME {
                long.push(e);
            } else if e[11] & ATTR_VOLUME != 0 || e[0] == b'.' {
                long = LongName::NONE;          // the label, and "." and ".."
            } else {
                let short = short_name(e);
                let directory = e[11] & ATTR_DIRECTORY != 0;
                let cluster = (le16(e, 20) << 16 | le16(e, 26)) & 0x0fff_ffff;
                return Ok(Some(Found {
                    name: long.finish(e).unwrap_or_else(|| short.clone()),
                    short,
                    directory,
                    cluster,
                    size: if directory { 0 } else { le32(e, 28) },
                    mtime: unix_time(le16(e, 24), le16(e, 22)),
                    slot,
                }));
            }
        }
    }
}

struct Node {
    volume: Arc<Volume>,
    directory: bool,
    cluster: u32,
    size: u32,
    mtime: u64,
    /// The directory it is in and its entry there, which only it has: an
    /// empty file has no cluster.
    home: (u32, u32),
    place: Mutex<Place>,
    /// Where a listing stopped: the index it would ask for next.
    listing: Mutex<Option<(usize, Scan)>>,
}

impl Node {
    fn new(volume: &Arc<Volume>, found: &Found, parent: u32) -> Arc<Node> {
        Arc::new(Node {
            volume: volume.clone(),
            directory: found.directory,
            cluster: found.cluster,
            size: found.size,
            mtime: found.mtime,
            home: (parent, found.slot),
            place: Mutex::new(None),
            listing: Mutex::new(None),
        })
    }
}

fn meta(directory: bool, cluster: u32, size: u32, mtime: u64) -> StatMeta {
    let kind = if directory { InodeKind::Dir } else { InodeKind::File };
    StatMeta {
        ino: cluster.max(1) as u64,
        size: size as u64,
        // The shell runs what it is asked to; FAT keeps no such bit.
        mode: if directory { 0o555 } else { 0o444 } & default_mode(kind) | 0o111,
        kind: kind_code(kind),
        nlink: 1,
        uid: 0,
        gid: 0,
        mtime,
    }
}

impl Inode for Node {
    fn kind(&self) -> InodeKind {
        if self.directory { InodeKind::Dir } else { InodeKind::File }
    }

    fn size(&self) -> u64 {
        self.size as u64
    }

    fn read_only(&self) -> bool {
        true
    }

    fn inode_key(&self) -> (usize, u64) {
        (Arc::as_ptr(&self.volume) as usize, self.open_identity().unwrap())
    }

    fn meta(&self) -> StatMeta {
        meta(self.directory, self.cluster, self.size, self.mtime)
    }

    fn open_identity(&self) -> Option<u64> {
        Some((self.home.0 as u64) << 32 | self.home.1 as u64)
    }

    fn read_at(&self, off: u64, buf: &mut [u8]) -> KResult<usize> {
        if self.directory {
            return Err(KError::IsADirectory);
        }
        if off >= self.size as u64 {
            return Ok(0);
        }
        let n = buf.len().min((self.size as u64 - off) as usize);
        let got = self.volume.read(self.cluster, off as u32, &mut buf[..n], &mut self.place.lock())?;
        // A chain shorter than the file's size: say so once past what is there.
        if got == 0 && n != 0 { Err(KError::Corrupt) } else { Ok(got) }
    }

    fn write_at(&self, _off: u64, _buf: &[u8]) -> KResult<usize> {
        Err(KError::ReadOnly)
    }

    fn truncate(&self, _len: u64) -> KResult<()> {
        Err(KError::ReadOnly)
    }

    fn create(&self, _name: &str, _kind: InodeKind) -> KResult<Arc<dyn Inode>> {
        Err(KError::ReadOnly)
    }

    fn create_symlink(&self, _name: &str, _target: &str) -> KResult<Arc<dyn Inode>> {
        Err(KError::ReadOnly)
    }

    fn rename_child(&self, _old: &str, _new: &str) -> KResult<()> {
        Err(KError::ReadOnly)
    }

    fn unlink(&self, _name: &str) -> KResult<()> {
        Err(KError::ReadOnly)
    }

    fn rmdir(&self, _name: &str) -> KResult<()> {
        Err(KError::ReadOnly)
    }

    fn set_mode(&self, _mode: u16) -> KResult<()> {
        Err(KError::ReadOnly)
    }

    fn set_owner(&self, _uid: Option<u16>, _gid: Option<u16>) -> KResult<()> {
        Err(KError::ReadOnly)
    }

    fn readdir(&self, index: usize) -> KResult<Option<DirEntry>> {
        if !self.directory {
            return Err(KError::NotADirectory);
        }
        let mut listing = self.listing.lock();
        let (mut at, mut scan) = match listing.take() {
            Some((at, scan)) if at <= index => (at, scan),
            _ => (0, Scan::new(self.cluster)),
        };
        loop {
            let Some(found) = scan.next(&self.volume)? else { return Ok(None) };
            at += 1;
            if at > index {
                *listing = Some((at, scan));
                let meta = meta(found.directory, found.cluster, found.size, found.mtime);
                return Ok(Some(DirEntry {
                    kind: if found.directory { InodeKind::Dir } else { InodeKind::File },
                    ino: meta.ino,
                    name: found.name,
                    meta: Some(meta),
                }));
            }
        }
    }

    /// By the long name or the short one, whatever the case, as on a PC.
    fn lookup(&self, name: &str) -> KResult<Arc<dyn Inode>> {
        if !self.directory {
            return Err(KError::NotADirectory);
        }
        let mut scan = Scan::new(self.cluster);
        while let Some(found) = scan.next(&self.volume)? {
            let same = |other: &str| {
                let lower = |s: &str| s.chars().flat_map(char::to_lowercase).collect::<String>();
                other == name || lower(other) == lower(name)
            };
            if same(&found.name) || same(&found.short) {
                return Ok(unsize!(Node::new(&self.volume, &found, self.cluster) => dyn Inode));
            }
        }
        Err(KError::NotFound)
    }
}

pub struct Fat32(Arc<Volume>);

impl Fat32 {
    /// The FAT32 volume on the card, which must be started.
    pub fn open() -> KResult<Arc<Fat32>> {
        Ok(Arc::new(Fat32(Arc::new(Volume::open()?))))
    }
}

impl FileSystem for Fat32 {
    fn name(&self) -> &str {
        "fat32"
    }

    fn read_only(&self) -> bool {
        true
    }

    fn root(&self) -> Arc<dyn Inode> {
        let root = Found {
            name: String::new(),
            short: String::new(),
            directory: true,
            cluster: self.0.root,
            size: 0,
            mtime: 0,
            slot: 0,
        };
        unsize!(Node::new(&self.0, &root, 0) => dyn Inode)
    }

    fn sync(&self) -> KResult<()> {
        Ok(())
    }

    /// All in use, if the volume does not say.
    fn stat(&self) -> FsStat {
        let bytes = self.0.cluster_bytes();
        FsStat {
            total_bytes: self.0.clusters as u64 * bytes as u64,
            used_bytes: (self.0.clusters - self.0.free_clusters().unwrap_or(0)) as u64 * bytes as u64,
            block_size: bytes,
        }
    }
}
