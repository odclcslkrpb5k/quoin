//! Decompression, into a buffer whose size is known before, within one budget for each image.

use crate::{Error, Image, ReadAt, Result};

/// The most an image may decompress to, in all, in bytes: far more than a name, a version and an
/// icon take, and little enough to be over in a moment.
pub const DECOMPRESS_MAX: u64 = 64 << 20;

/// The most history a stream may ask its decoder to keep, in bytes. No block is over 1 MiB, so none
/// needs more than that; this is what zstd's own specification says every decoder should accept.
const WINDOW_MAX: usize = 8 << 20;

/// How much history an xz decoder starts with, in bytes: a metadata block's worth. It grows to what
/// the stream asks for, up to [`WINDOW_MAX`].
const XZ_DICTIONARY_START: usize = 8 << 10;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Compression {
    Gzip,
    Xz,
    Zstd,
}

impl Compression {
    /// By its number in the superblock. The format has others (lzma, lzo, lz4), which `AppImage`s
    /// don't use.
    pub(crate) fn from_id(id: u16) -> Option<Self> {
        match id {
            1 => Some(Self::Gzip),
            4 => Some(Self::Xz),
            6 => Some(Self::Zstd),
            _ => None,
        }
    }

    /// Decompresses all of `input` to the start of `out`: how much came out.
    fn unpack(self, input: &[u8], out: &mut [u8]) -> Result<usize> {
        match self {
            // squashfs says gzip, and means zlib's framing.
            Self::Gzip => {
                let whole = paranoid_inflate::zlib(input, out.len());
                let room = out.get_mut(..whole.data.len());
                let (None, Some(room)) = (whole.problem, room) else {
                    return Err(Error::Bad("bad gzip data"));
                };
                room.copy_from_slice(&whole.data);
                Ok(whole.data.len())
            }
            Self::Xz => unpack_xz(input, out),
            Self::Zstd => {
                let mut decoder = ruzstd::decoding::FrameDecoder::new();
                let window = u64::try_from(WINDOW_MAX).unwrap_or(u64::MAX);
                decoder.set_max_window_size(window);
                decoder.decode_all(input, out).map_err(|_error| Error::Bad("bad zstd data"))
            }
        }
    }
}

fn unpack_xz(input: &[u8], out: &mut [u8]) -> Result<usize> {
    let bad = Error::Bad("bad xz data");
    let mut decoder = xz4rust::XzDecoder::with_alloc_dict_size(XZ_DICTIONARY_START, WINDOW_MAX);
    let (mut read, mut written) = (0_usize, 0_usize);
    loop {
        let from = input.get(read..).ok_or(bad)?;
        let to = out.get_mut(written..).ok_or(bad)?;
        let step = decoder.decode(from, to).map_err(|_error| bad)?;
        read = read.checked_add(step.input_consumed()).ok_or(bad)?;
        written = written.checked_add(step.output_produced()).ok_or(bad)?;
        if step.is_end_of_stream() {
            return Ok(written);
        }
        // Cut short, or more comes out than there is room for.
        if !step.made_progress() {
            return Err(bad);
        }
    }
}

impl<R: ReadAt> Image<R> {
    /// Decompresses `input` to the start of `out`: how much came out. All the room there is counts
    /// against the budget first, so no single block can go far past it.
    pub(crate) fn decompress(&mut self, input: &[u8], out: &mut [u8]) -> Result<usize> {
        let too_much = Error::Bad("too much to decompress");
        let room = u64::try_from(out.len()).map_err(|_too_large| too_much)?;
        if self.decompressed.checked_add(room).is_none_or(|total| total > DECOMPRESS_MAX) {
            return Err(too_much);
        }
        let got = self.compression.unpack(input, out)?;
        let used = u64::try_from(got).map_err(|_too_large| too_much)?;
        self.decompressed = self.decompressed.checked_add(used).ok_or(too_much)?;
        Ok(got)
    }
}
