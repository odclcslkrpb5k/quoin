//! Metadata: inodes, directories and tables lie in a stream of blocks of at most 8 KiB, each with
//! its size before it, and usually compressed.

use crate::{Error, Image, ReadAt, Result, field};

/// The most a metadata block holds, by the format, in bytes.
pub(crate) const META_MAX: usize = 8192;
/// Set in a metadata block's size when it is stored as it is.
const STORED: u16 = 0x8000;

/// A place in the stream.
#[derive(Debug)]
pub(crate) struct Meta {
    /// Where in the image the next block is.
    next: u64,
    block: Vec<u8>,
    pos: usize,
}

impl<R: ReadAt> Image<R> {
    /// The place `offset` bytes into the block that is `block` bytes into the table at `table`.
    pub(crate) fn meta_at(&mut self, table: u64, block: u64, offset: usize) -> Result<Meta> {
        let next =
            table.checked_add(block).ok_or(Error::Bad("a metadata reference past its end"))?;
        let mut meta = Meta { next, block: Vec::new(), pos: 0 };
        self.next_block(&mut meta)?;
        if offset > meta.block.len() {
            return Err(Error::Bad("an offset past its metadata block"));
        }
        meta.pos = offset;
        Ok(meta)
    }

    fn next_block(&mut self, meta: &mut Meta) -> Result<()> {
        let past = Error::Bad("a metadata reference past its end");
        let mut header = [0; 2];
        self.read_raw(meta.next, &mut header)?;
        let header = u16::from_le_bytes(header);
        let stored = usize::from(header & !STORED);
        if stored == 0 || stored > META_MAX {
            return Err(Error::Bad("a metadata block of a bad size"));
        }
        let mut raw = vec![0; stored];
        let start = meta.next.checked_add(2).ok_or(past)?;
        self.read_raw(start, &mut raw)?;
        meta.next = start.checked_add(u64::from(header & !STORED)).ok_or(past)?;
        meta.pos = 0;
        meta.block = if header & STORED == 0 {
            let mut unpacked = vec![0; META_MAX];
            let len = self.decompress(&raw, &mut unpacked)?;
            unpacked.truncate(len);
            unpacked
        } else {
            raw
        };
        if meta.block.is_empty() { Err(Error::Bad("an empty metadata block")) } else { Ok(()) }
    }

    /// Fills `out` from the stream, going on to the next block as often as needed.
    pub(crate) fn take(&mut self, meta: &mut Meta, mut out: &mut [u8]) -> Result<()> {
        while !out.is_empty() {
            let mut rest = meta.block.get(meta.pos..).unwrap_or_default();
            if rest.is_empty() {
                self.next_block(meta)?;
                rest = &meta.block;
            }
            let len = rest.len().min(out.len());
            let (Some((now, later)), Some(from)) = (out.split_at_mut_checked(len), rest.get(..len))
            else {
                return Err(Error::Bad("cut short"));
            };
            now.copy_from_slice(from);
            meta.pos = meta.pos.checked_add(len).ok_or(Error::Bad("cut short"))?;
            out = later;
        }
        Ok(())
    }

    /// The next `N` bytes, as a record.
    pub(crate) fn record<const N: usize>(&mut self, meta: &mut Meta) -> Result<Record<N>> {
        let mut bytes = [0; N];
        self.take(meta, &mut bytes)?;
        Ok(Record(bytes))
    }
}

/// Little-endian fields at fixed places in `N` bytes.
#[derive(Debug)]
pub(crate) struct Record<const N: usize>([u8; N]);

impl<const N: usize> Record<N> {
    pub(crate) fn u16(&self, at: usize) -> Result<u16> {
        Ok(u16::from_le_bytes(field(&self.0, at)?))
    }

    pub(crate) fn u32(&self, at: usize) -> Result<u32> {
        Ok(u32::from_le_bytes(field(&self.0, at)?))
    }

    pub(crate) fn u64(&self, at: usize) -> Result<u64> {
        Ok(u64::from_le_bytes(field(&self.0, at)?))
    }
}
