//! Reads files out of a squashfs image (format 4.0), as found inside `AppImage`s. For images made by
//! strangers: every offset and size is checked against the image and against the limits below, and
//! what is decompressed is capped in all, so a hostile image ends in an error, never in a crash or
//! a hang. gzip, zstd and xz; other compressions are refused.
//!
//! It opens nothing itself: the image is whatever [`ReadAt`] reads (CD-10).

mod inflate;
mod meta;
mod tree;

use std::fmt;

pub use inflate::DECOMPRESS_MAX;
pub use tree::{ENTRIES_MAX, LINKS_MAX, STEPS_MAX};

use inflate::Compression;

/// Where an image is read from.
pub trait ReadAt {
    /// Fills `buf` from `offset` on, or says it can't: past the end, or an error.
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> bool;
}

/// Why something couldn't be read from an image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The image is damaged, hostile, or of a kind not supported: how.
    Bad(&'static str),
    /// No such file in the image.
    NotFound,
    /// The file is bigger than the caller accepts.
    TooBig,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bad(what) => write!(f, "Not a readable squashfs image: {what}"),
            Self::NotFound => f.write_str("Not in the image"),
            Self::TooBig => f.write_str("Too big"),
        }
    }
}

impl std::error::Error for Error {}

type Result<T> = std::result::Result<T, Error>;

/// The first four bytes of every image, "hsqs".
const MAGIC: u32 = 0x7371_7368;
/// How long the superblock is, by the format.
const SUPERBLOCK_LEN: usize = 96;
/// The smallest and largest data block the format allows, as powers of two: 4 KiB and 1 MiB.
const BLOCK_LOG: std::ops::RangeInclusive<u16> = 12..=20;

/// An image, opened. Its two budgets, for names and for decompressed bytes, cover everything read
/// through it, however many calls that takes.
#[derive(Debug)]
pub struct Image<R> {
    source: R,
    /// The image is `size` bytes from `base`.
    base: u64,
    size: u64,
    block_size: usize,
    compression: Compression,
    fragments: u32,
    root: u64,
    inode_table: u64,
    dir_table: u64,
    fragment_table: u64,
    decompressed: u64,
    entries: u32,
}

/// The `N` bytes at `at`; an error when `bytes` is shorter.
fn field<const N: usize>(bytes: &[u8], at: usize) -> Result<[u8; N]> {
    bytes.get(at..).and_then(|rest| rest.first_chunk()).copied().ok_or(Error::Bad("cut short"))
}

impl<R: ReadAt> Image<R> {
    /// The image that starts at `base` in a file of `size` bytes.
    ///
    /// # Errors
    ///
    /// When there is no image there that this can read.
    pub fn open(source: R, base: u64, size: u64) -> Result<Self> {
        let size =
            size.checked_sub(base).ok_or(Error::Bad("it starts past the end of the file"))?;
        let mut image = Self {
            source,
            base,
            size,
            block_size: 0,
            compression: Compression::Gzip,
            fragments: 0,
            root: 0,
            inode_table: 0,
            dir_table: 0,
            fragment_table: 0,
            decompressed: 0,
            entries: 0,
        };
        let mut superblock = [0; SUPERBLOCK_LEN];
        image.read_raw(0, &mut superblock)?;
        if u32::from_le_bytes(field(&superblock, 0)?) != MAGIC {
            return Err(Error::Bad("no squashfs magic"));
        }
        if u16::from_le_bytes(field(&superblock, 28)?) != 4 {
            return Err(Error::Bad("not version 4"));
        }
        let block_log = u16::from_le_bytes(field(&superblock, 22)?);
        let block_size = u32::from_le_bytes(field(&superblock, 12)?);
        if !BLOCK_LOG.contains(&block_log)
            || 1_u32.checked_shl(block_log.into()) != Some(block_size)
        {
            return Err(Error::Bad("a bad block size"));
        }
        image.block_size =
            usize::try_from(block_size).map_err(|_too_large| Error::Bad("a bad block size"))?;
        image.compression = Compression::from_id(u16::from_le_bytes(field(&superblock, 20)?))
            .ok_or(Error::Bad("unsupported compression"))?;
        image.fragments = u32::from_le_bytes(field(&superblock, 16)?);
        image.root = u64::from_le_bytes(field(&superblock, 32)?);
        image.inode_table = u64::from_le_bytes(field(&superblock, 64)?);
        image.dir_table = u64::from_le_bytes(field(&superblock, 72)?);
        image.fragment_table = u64::from_le_bytes(field(&superblock, 80)?);
        if image.inode_table >= image.size || image.dir_table >= image.size {
            return Err(Error::Bad("tables past its end"));
        }
        Ok(image)
    }

    /// Fills `buf` from `offset` in the image on.
    fn read_raw(&mut self, offset: u64, buf: &mut [u8]) -> Result<()> {
        let past = Error::Bad("something past its end");
        let len = u64::try_from(buf.len()).map_err(|_too_large| past)?;
        if offset.checked_add(len).is_none_or(|end| end > self.size) {
            return Err(past);
        }
        let at = self.base.checked_add(offset).ok_or(past)?;
        if self.source.read_at(at, buf) { Ok(()) } else { Err(Error::Bad("it can't be read")) }
    }
}
