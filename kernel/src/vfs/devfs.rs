
use super::inode::{DirEntry, FileSystem, FsStat, Inode, InodeKind};
use super::mount::MAX_NAME_LEN;
use crate::arch::sync::Mutex;
use crate::prelude::*;

pub trait Device: Send + Sync {
    fn read(&self, off: u64, buf: &mut [u8]) -> KResult<usize>;

    fn write(&self, off: u64, buf: &[u8]) -> KResult<usize>;

    fn ioctl(&self, cmd: u32, arg: usize) -> KResult<usize> {
        let _ = (cmd, arg);
        Err(KError::NotSupported)
    }
}

/// What `/dev` holds, one entry per name.
///
/// Nodes and not devices, so that `/dev/pts` can be a directory beside the
/// character devices. A table of `Arc<dyn Device>` was enough while everything in
/// here was flat, and the first thing that is not -- the pty directory -- cannot be
/// expressed as one: a device has no `lookup`, so a name beneath it can never be
/// resolved. `register` still takes a `Device` and wraps it, so nothing that
/// already calls it had to change.
type DevTable = Arc<Mutex<Vec<(String, Arc<dyn Inode>)>>>;

pub struct DevFs {
    table: DevTable,

    root: Arc<DevRoot>,
}

impl DevFs {
    pub fn new() -> Arc<DevFs> {
        let table: DevTable = Arc::new(Mutex::new(Vec::new()));
        let root = Arc::new(DevRoot {
            table: table.clone(),
        });
        Arc::new(DevFs { table, root })
    }
}

impl FileSystem for DevFs {
    fn name(&self) -> &str {
        "devfs"
    }

    fn root(&self) -> Arc<dyn Inode> {
        unsize!(self.root.clone() => dyn Inode)
    }

    fn sync(&self) -> KResult<()> {
        Ok(())
    }

    fn stat(&self) -> FsStat {
        FsStat::default()
    }
}

struct DevRoot {
    table: DevTable,
}

impl Inode for DevRoot {
    fn kind(&self) -> InodeKind {
        InodeKind::Dir
    }

    fn size(&self) -> u64 {
        0
    }

    fn read_at(&self, _off: u64, _buf: &mut [u8]) -> KResult<usize> {
        Err(KError::IsADirectory)
    }

    fn write_at(&self, _off: u64, _buf: &[u8]) -> KResult<usize> {
        Err(KError::IsADirectory)
    }

    fn readdir(&self, index: usize) -> KResult<Option<DirEntry>> {
        let table = self.table.lock();
        match table.get(index) {
            Some((name, node)) => Ok(Some(DirEntry {
                name: name.clone(),
                kind: node.kind(),
                ino: (index as u64).saturating_add(1),
                meta: None,
            })),
            None => Ok(None),
        }
    }

    fn lookup(&self, name: &str) -> KResult<Arc<dyn Inode>> {
        let table = self.table.lock();
        for (n, node) in table.iter() {
            if n == name {
                return Ok(node.clone());
            }
        }
        Err(KError::NotFound)
    }

    fn create(&self, _name: &str, _kind: InodeKind) -> KResult<Arc<dyn Inode>> {
        Err(KError::PermissionDenied)
    }

    fn unlink(&self, _name: &str) -> KResult<()> {
        Err(KError::PermissionDenied)
    }
}

struct DevNode {
    dev: Arc<dyn Device>,
}

impl Inode for DevNode {
    fn kind(&self) -> InodeKind {
        InodeKind::Device
    }

    fn size(&self) -> u64 {
        0
    }

    fn read_at(&self, off: u64, buf: &mut [u8]) -> KResult<usize> {
        self.dev.read(off, buf)
    }

    fn write_at(&self, off: u64, buf: &[u8]) -> KResult<usize> {
        self.dev.write(off, buf)
    }

    fn truncate(&self, _len: u64) -> KResult<()> {
        Ok(())
    }

    fn ioctl(&self, cmd: u32, arg: usize) -> KResult<usize> {
        self.dev.ioctl(cmd, arg)
    }
}

/// Adds a node under `/dev` by name.
///
/// Used for things that are not plain devices, such as the pty directory.
pub fn register_node(devfs: &Arc<DevFs>, name: &str, node: Arc<dyn Inode>) -> KResult<()> {
    if name.len() > MAX_NAME_LEN {
        return Err(KError::NameTooLong);
    }
    let mut table = devfs.table.lock();
    if table.iter().any(|(n, _)| n == name) {
        return Err(KError::AlreadyExists);
    }
    table.push((String::from(name), node));
    Ok(())
}

pub fn register(devfs: &Arc<DevFs>, name: &str, dev: Arc<dyn Device>) -> KResult<()> {
    register_node(devfs, name, unsize!(Arc::new(DevNode { dev }) => dyn Inode))
}

pub fn init() -> KResult<Arc<DevFs>> {
    let devfs = DevFs::new();
    register(&devfs, "null", unsize!(Arc::new(NullDevice) => dyn Device))?;
    register(&devfs, "zero", unsize!(Arc::new(ZeroDevice) => dyn Device))?;
    register_node(&devfs, "console", crate::tty::console())?;
    register_node(&devfs, "tty", crate::tty::console())?;
    register(&devfs, "kernel", unsize!(Arc::new(crate::image::Image) => dyn Device))?;
    register(&devfs, "bl616", unsize!(Arc::new(crate::link::Bl616) => dyn Device))?;
    register(&devfs, "bluetooth", unsize!(Arc::new(crate::link::Bluetooth) => dyn Device))?;
    register(&devfs, "net", unsize!(Arc::new(crate::net::NetDevice) => dyn Device))?;
    register(&devfs, "random", unsize!(Arc::new(crate::random::Random) => dyn Device))?;
    register_node(&devfs, "share", unsize!(Arc::new(crate::share::ShareNode) => dyn Inode))?;
    register_node(&devfs, "fb", unsize!(Arc::new(crate::screen::ScreenNode) => dyn Inode))?;
    register_node(&devfs, "dsp", unsize!(Arc::new(crate::sound::SoundNode) => dyn Inode))?;
    register(&devfs, "mouse", unsize!(Arc::new(crate::input::MouseDevice) => dyn Device))?;
    register(&devfs, "gamepad", unsize!(Arc::new(crate::input::PadDevice) => dyn Device))?;
    register(&devfs, "restart", unsize!(Arc::new(crate::restart::RestartDevice) => dyn Device))?;
    register(&devfs, "core", unsize!(Arc::new(crate::cores::CoreDevice) => dyn Device))?;
    register(&devfs, "led", unsize!(Arc::new(crate::led::Led) => dyn Device))?;
    register(&devfs, "i2c", unsize!(Arc::new(crate::i2c::I2cDevice) => dyn Device))?;
    register(&devfs, "i2cscan", unsize!(Arc::new(crate::i2c::ScanDevice) => dyn Device))?;
    register(&devfs, "rtc", unsize!(Arc::new(crate::i2c::clock::RtcDevice) => dyn Device))?;
    register(&devfs, "wii", unsize!(Arc::new(crate::i2c::wii::WiiDevice) => dyn Device))?;
    register(&devfs, "ktest", unsize!(Arc::new(crate::ktest::KTest) => dyn Device))?;
    Ok(devfs)
}

struct NullDevice;
impl Device for NullDevice {
    fn read(&self, _off: u64, _buf: &mut [u8]) -> KResult<usize> {
        Ok(0)
    }
    fn write(&self, _off: u64, buf: &[u8]) -> KResult<usize> {
        Ok(buf.len())
    }
}

struct ZeroDevice;
impl Device for ZeroDevice {
    fn read(&self, _off: u64, buf: &mut [u8]) -> KResult<usize> {
        for b in buf.iter_mut() {
            *b = 0;
        }
        Ok(buf.len())
    }
    fn write(&self, _off: u64, buf: &[u8]) -> KResult<usize> {
        Ok(buf.len())
    }
}
