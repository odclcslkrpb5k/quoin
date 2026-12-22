//! Inodes, directories, paths and the contents of files.

use crate::meta::{META_MAX, Meta};
use crate::{Error, Image, ReadAt, Result};

/// The most names read from an image, in all: more than any `AppImage` has at its top or on the way
/// to what is looked for in it.
pub const ENTRIES_MAX: u32 = 65536;
/// The most symbolic links followed for one path. A loop ends here.
pub const LINKS_MAX: u32 = 8;
/// The most parts of a path walked, those of links in it included.
pub const STEPS_MAX: u32 = 256;

/// The longest symbolic link accepted, in bytes: Linux's own limit for a path.
const TARGET_MAX: usize = 4096;
/// The longest name in a directory, by the format and by Linux, in bytes.
const NAME_MAX: usize = 256;
/// The most names after one directory header, by the format.
const NAMES_PER_HEADER: u32 = 256;
/// What a file with no tail in a fragment block says instead of the block's number.
const NO_FRAGMENT: u32 = u32::MAX;
/// Set in a data block's size when it is stored as it is; the bits below it are the size.
const STORED: u32 = 1 << 24;
/// How many fragment entries a metadata block holds: 8 KiB of 16 bytes each.
const FRAGMENTS_PER_BLOCK: u32 = 512;
/// How long a fragment entry is, by the format, in bytes.
const FRAGMENT_LEN: usize = 16;

#[derive(Debug)]
enum Inode {
    Folder(Folder),
    File(File),
    Link(Vec<u8>),
    /// A device, a pipe or a socket: nothing to read.
    Other,
}

#[derive(Clone, Copy, Debug)]
struct Folder {
    block: u32,
    offset: u16,
    size: u32,
}

#[derive(Clone, Copy, Debug)]
struct File {
    start: u64,
    size: u64,
    fragment: u32,
    fragment_offset: u32,
}

/// Whether to go on with the next name.
#[derive(PartialEq, Eq)]
enum Next {
    Go,
    Stop,
}

/// Is `name` one that a file can have? Not `.` and `..`, which the format leaves out, and nothing
/// that would be more than one name in a path.
fn valid_name(name: &[u8]) -> bool {
    !name.is_empty() && name != b"." && name != b".." && !name.iter().any(|b| matches!(b, 0 | b'/'))
}

/// Puts the parts of `path` on top of `parts`, the first one uppermost.
fn push_parts(parts: &mut Vec<Vec<u8>>, path: &[u8]) {
    parts.extend(path.split(|b| *b == b'/').rev().filter(|p| !p.is_empty()).map(<[u8]>::to_vec));
}

impl<R: ReadAt> Image<R> {
    /// The names in the image's top folder, in its order.
    ///
    /// # Errors
    ///
    /// When the image is damaged there, or has too many names.
    pub fn root_names(&mut self) -> Result<Vec<Vec<u8>>> {
        let Inode::Folder(root) = self.inode(self.root)?.0 else {
            return Err(Error::Bad("its top isn't a directory"));
        };
        let mut names = Vec::new();
        self.walk(root, |name, _| {
            names.push(name.to_vec());
            Next::Go
        })?;
        Ok(names)
    }

    /// The contents of the regular file at `path`, its parts separated by `/`. Symbolic links are
    /// followed when they stay inside the image; one that starts with `/` starts at its top.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`]; [`Error::TooBig`] when it has more than `max` bytes; or how the image
    /// is damaged.
    pub fn read(&mut self, path: &[u8], max: usize) -> Result<Vec<u8>> {
        let (file, sizes) = self.resolve(path)?;
        let size = usize::try_from(file.size).map_err(|_too_large| Error::TooBig)?;
        if size > max {
            return Err(Error::TooBig);
        }
        self.contents(file, sizes, size)
    }

    /// The inode that `reference` points at. For a file, the stream is left at its block sizes.
    fn inode(&mut self, reference: u64) -> Result<(Inode, Meta)> {
        let bad = Error::Bad("a bad inode reference");
        let offset = usize::try_from(reference & 0xffff).map_err(|_too_large| bad)?;
        if offset >= META_MAX {
            return Err(bad);
        }
        let mut meta = self.meta_at(self.inode_table, reference >> 16, offset)?;
        // Type, permissions, owner, group, time and number.
        let kind = self.record::<16>(&mut meta)?.u16(0)?;
        let inode = match kind {
            // block, links, size, offset, parent
            1 => {
                let r = self.record::<16>(&mut meta)?;
                Inode::Folder(Folder {
                    block: r.u32(0)?,
                    size: r.u16(8)?.into(),
                    offset: r.u16(10)?,
                })
            }
            // links, size, block, parent, index count, offset (then an index, which isn't needed)
            8 => {
                let r = self.record::<24>(&mut meta)?;
                Inode::Folder(Folder { size: r.u32(4)?, block: r.u32(8)?, offset: r.u16(18)? })
            }
            // start, fragment, offset in it, size
            2 => {
                let r = self.record::<16>(&mut meta)?;
                Inode::File(File {
                    start: r.u32(0)?.into(),
                    fragment: r.u32(4)?,
                    fragment_offset: r.u32(8)?,
                    size: r.u32(12)?.into(),
                })
            }
            // start, size, sparse, links, fragment, offset in it, attributes
            9 => {
                let r = self.record::<40>(&mut meta)?;
                Inode::File(File {
                    start: r.u64(0)?,
                    size: r.u64(8)?,
                    fragment: r.u32(28)?,
                    fragment_offset: r.u32(32)?,
                })
            }
            // links, length, then the target
            3 | 10 => {
                let bad = Error::Bad("a symbolic link of a bad length");
                let len = usize::try_from(self.record::<8>(&mut meta)?.u32(4)?)
                    .map_err(|_too_large| bad)?;
                if len == 0 || len > TARGET_MAX {
                    return Err(bad);
                }
                let mut target = vec![0; len];
                self.take(&mut meta, &mut target)?;
                if target.contains(&0) {
                    return Err(Error::Bad("a symbolic link with a NUL in it"));
                }
                Inode::Link(target)
            }
            _ => Inode::Other,
        };
        Ok((inode, meta))
    }

    /// Gives each name in `folder`, with its inode's reference, to `each` until that says stop.
    fn walk(&mut self, folder: Folder, mut each: impl FnMut(&[u8], u64) -> Next) -> Result<()> {
        let short = Error::Bad("a directory cut short");
        // The format counts "." and "..", which aren't there, as 3 bytes.
        let mut left = folder.size.checked_sub(3).ok_or(Error::Bad("a directory of a bad size"))?;
        if left == 0 {
            return Ok(());
        }
        let mut meta = self.meta_at(self.dir_table, folder.block.into(), folder.offset.into())?;
        while left > 0 {
            // How many names follow, less one; where their inodes are; a base for their numbers.
            left = left.checked_sub(12).ok_or(short)?;
            let header = self.record::<12>(&mut meta)?;
            let last = header.u32(0)?;
            let block = u64::from(header.u32(4)?) << 16;
            if last >= NAMES_PER_HEADER {
                return Err(Error::Bad("a directory header for too many names"));
            }
            for _ in 0..=last {
                // The inode's offset, its number, its type, and the name's length less one.
                left = left.checked_sub(8).ok_or(short)?;
                let entry = self.record::<8>(&mut meta)?;
                let bad = Error::Bad("a bad name in a directory");
                let len = u32::from(entry.u16(6)?).checked_add(1).ok_or(bad)?;
                left = left.checked_sub(len).ok_or(bad)?;
                let mut name = [0; NAME_MAX];
                let len = usize::try_from(len).map_err(|_too_large| bad)?;
                let name = name.get_mut(..len).ok_or(bad)?;
                self.take(&mut meta, name)?;
                if !valid_name(name) {
                    return Err(bad);
                }
                self.entries = self.entries.saturating_add(1);
                if self.entries > ENTRIES_MAX {
                    return Err(Error::Bad("too many names"));
                }
                if each(name, block | u64::from(entry.u16(0)?)) == Next::Stop {
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    /// The regular file at `path`, and the stream at its block sizes.
    fn resolve(&mut self, path: &[u8]) -> Result<(File, Meta)> {
        let not_a_file = Error::Bad("a path to something that isn't a file");
        // The folders above the current one, down from the image's top, which has no "..".
        let mut above: Vec<u64> = Vec::new();
        let mut here = self.root;
        let mut parts = Vec::new();
        push_parts(&mut parts, path);
        let (mut links, mut steps) = (0_u32, 0_u32);
        while let Some(part) = parts.pop() {
            steps = steps.saturating_add(1);
            if steps > STEPS_MAX {
                return Err(Error::Bad("a path too long to follow"));
            }
            if part == b"." {
                continue;
            }
            if part == b".." {
                here = above.pop().ok_or(Error::Bad("a path leading outside it"))?;
                continue;
            }
            let Inode::Folder(folder) = self.inode(here)?.0 else {
                return Err(Error::Bad("a path through something that isn't a directory"));
            };
            let mut found = None;
            self.walk(folder, |name, reference| {
                if name != part {
                    return Next::Go;
                }
                found = Some(reference);
                Next::Stop
            })?;
            let reference = found.ok_or(Error::NotFound)?;
            let (inode, meta) = self.inode(reference)?;
            match inode {
                Inode::Link(target) => {
                    links = links.saturating_add(1);
                    if links > LINKS_MAX {
                        return Err(Error::Bad("too many symbolic links"));
                    }
                    if target.first() == Some(&b'/') {
                        above.clear();
                        here = self.root;
                    }
                    push_parts(&mut parts, &target);
                }
                Inode::Folder(_) => {
                    above.push(here);
                    here = reference;
                }
                Inode::File(file) if parts.is_empty() => return Ok((file, meta)),
                Inode::File(_) | Inode::Other => return Err(not_a_file),
            }
        }
        Err(not_a_file)
    }

    /// The `size` bytes of `file`, whose block sizes are next in `sizes`.
    fn contents(&mut self, file: File, mut sizes: Meta, size: usize) -> Result<Vec<u8>> {
        let mut data = vec![0; size];
        let mut at = file.start;
        for part in data.chunks_mut(self.block_size) {
            // The last part, when it is a short one, may lie in a block shared with other files.
            if part.len() < self.block_size && file.fragment != NO_FRAGMENT {
                self.fragment(file, part)?;
            } else {
                let stored = self.record::<4>(&mut sizes)?.u32(0)?;
                self.block(&mut at, stored, part)?;
            }
        }
        Ok(data)
    }

    /// The block at `at` that fills `out`, and moves `at` past it. `stored`: its size there, and
    /// whether it is compressed.
    fn block(&mut self, at: &mut u64, stored: u32, out: &mut [u8]) -> Result<()> {
        let wrong = Error::Bad("a data block of the wrong size");
        let len = stored & !STORED;
        if len == 0 {
            // Nothing stored: all zeros, which `out` is already.
            return Ok(());
        }
        let raw = self.stored(*at, len)?;
        *at = at.checked_add(len.into()).ok_or(wrong)?;
        if stored & STORED == 0 {
            if self.decompress(&raw, out)? != out.len() {
                return Err(wrong);
            }
        } else if raw.len() == out.len() {
            out.copy_from_slice(&raw);
        } else {
            return Err(wrong);
        }
        Ok(())
    }

    /// Fills `out` with the tail of `file`, from its fragment block.
    fn fragment(&mut self, file: File, out: &mut [u8]) -> Result<()> {
        let missing = Error::Bad("a missing fragment");
        if file.fragment >= self.fragments {
            return Err(missing);
        }
        // The table says where each metadata block of entries is.
        let table = u64::from(file.fragment / FRAGMENTS_PER_BLOCK)
            .checked_mul(8)
            .and_then(|skip| self.fragment_table.checked_add(skip))
            .ok_or(missing)?;
        let mut place = [0; 8];
        self.read_raw(table, &mut place)?;
        let index = usize::try_from(file.fragment % FRAGMENTS_PER_BLOCK)
            .ok()
            .and_then(|index| index.checked_mul(FRAGMENT_LEN))
            .ok_or(missing)?;
        let mut meta = self.meta_at(0, u64::from_le_bytes(place), index)?;
        let entry = self.record::<FRAGMENT_LEN>(&mut meta)?;
        let stored = entry.u32(8)?;
        let mut block = self.stored(entry.u64(0)?, stored & !STORED)?;
        if stored & STORED == 0 {
            let mut unpacked = vec![0; self.block_size];
            let len = self.decompress(&block, &mut unpacked)?;
            unpacked.truncate(len);
            block = unpacked;
        }
        let tail = usize::try_from(file.fragment_offset)
            .ok()
            .and_then(|from| block.get(from..)?.get(..out.len()))
            .ok_or(Error::Bad("a fragment too short"))?;
        out.copy_from_slice(tail);
        Ok(())
    }

    /// The `len` bytes stored at `at`, a data block's or a fragment block's.
    fn stored(&mut self, at: u64, len: u32) -> Result<Vec<u8>> {
        let bad = Error::Bad("a data block of a bad size");
        let len = usize::try_from(len).map_err(|_too_large| bad)?;
        if len == 0 || len > self.block_size {
            return Err(bad);
        }
        let mut raw = vec![0; len];
        self.read_raw(at, &mut raw)?;
        Ok(raw)
    }
}
