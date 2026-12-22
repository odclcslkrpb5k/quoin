//! Icons: a PNG or an SVG from a stranger, as pixels of the size asked for.

use paranoid_png::Raster;
use resvg::{tiny_skia, usvg};

/// How far into a file an SVG's root element must start: after an XML declaration, comments and a
/// doctype, in bytes.
const SVG_WITHIN: usize = 1024;

/// What decoding a PNG may cost: 4096 pixels a side, far past any icon, and about 4 seconds, less
/// than the program's own limit.
const PNG_LIMITS: paranoid_png::Limits =
    paranoid_png::Limits { max_side: 4096, max_pixels: 4096 * 4096, max_work: 1 << 32 };

/// Pixels, each `0xAARRGGBB` with its colours multiplied by its opacity, as cairo has them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u32>,
}

/// The picture in `bytes`, scaled to fit `side` by `side` and fill it one way. `None` when it is
/// neither a PNG nor an SVG, or can't be decoded.
#[must_use]
pub fn icon(bytes: &[u8], side: u32) -> Option<Picture> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        let image = paranoid_png::decode(bytes, PNG_LIMITS).ok()?;
        return scaled(&image.raster, side);
    }
    let start = bytes.get(..SVG_WITHIN).unwrap_or(bytes);
    if start.windows(4).any(|w| w == b"<svg") { drawn(bytes, side) } else { None }
}

/// The size that `width` by `height` takes in a square of `side`: its proportions kept, to the
/// nearest pixel, and never nothing.
fn fitted(width: u32, height: u32, side: u32) -> Option<(u32, u32)> {
    let larger = u64::from(width.max(height));
    let scale = |length: u32| {
        let twice = u64::from(length).checked_mul(u64::from(side))?.checked_mul(2)?;
        let nearest = twice.checked_add(larger)?.checked_div(larger.checked_mul(2)?)?;
        u32::try_from(nearest.max(1)).ok()
    };
    Some((scale(width)?, scale(height)?))
}

/// An SVG, drawn at its size in the square. Nothing outside it is read: no linked files, no fonts
/// (so text in one isn't drawn), no pictures inside it.
fn drawn(bytes: &[u8], side: u32) -> Option<Picture> {
    // The default resolver opens whatever file a picture's link names.
    let nothing_loaded = usvg::Resolvers {
        image_href: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _, _| None),
            resolve_string: Box::new(|_, _, _| None),
        },
    };
    let tree = usvg::Tree::from_data(bytes, &usvg::Options::default(), &nothing_loaded).ok()?;
    let own = tree.size().to_int_size();
    let (width, height) = fitted(own.width(), own.height(), side)?;
    let whole = tiny_skia::IntSize::from_wh(width, height)?.to_size();
    let mut canvas = tiny_skia::Pixmap::new(width, height)?;
    let stretch = tiny_skia::Transform::from_scale(
        whole.width() / tree.size().width(),
        whole.height() / tree.size().height(),
    );
    resvg::render(&tree, stretch, &mut canvas.as_mut());
    let pixels = canvas
        .pixels()
        .iter()
        .map(|p| u32::from_be_bytes([p.alpha(), p.red(), p.green(), p.blue()]))
        .collect();
    Some(Picture { width, height, pixels })
}

/// Which source pixels make one pixel of the result, along one axis: the first of them, and the
/// weight of each. A triangle as wide as a pixel of the result, or of the source when that is
/// wider: an average when shrinking, a straight blend between neighbours when growing.
struct Mix {
    first: usize,
    weights: Vec<u64>,
}

fn mixes(from: u32, to: u32) -> Option<Vec<Mix>> {
    // Distances in units of 1 / (2 * to) of a source pixel, so that every centre is a whole number.
    let (from, to) = (u64::from(from), u64::from(to));
    let reach = from.max(to).checked_mul(2)?;
    let pixel = to.checked_mul(2)?;
    let mix_at = |at: u64| {
        let centre = at.checked_mul(2)?.checked_add(1)?.checked_mul(from)?;
        let first = centre.saturating_sub(reach).checked_div(pixel)?;
        let last = centre.checked_add(reach)?.checked_div(pixel)?.min(from.checked_sub(1)?);
        let weight = |source: u64| {
            let there = source.checked_mul(2)?.checked_add(1)?.checked_mul(to)?;
            Some(reach.saturating_sub(centre.abs_diff(there)))
        };
        Some(Mix {
            first: usize::try_from(first).ok()?,
            weights: (first..=last).map(weight).collect::<Option<_>>()?,
        })
    };
    (0..to).map(mix_at).collect()
}

/// The samples under `mix`, `step` apart from `start` on, as one.
fn mixed(samples: &[u8], start: usize, step: usize, mix: &Mix) -> Option<u8> {
    let first = mix.first.checked_mul(step)?.checked_add(start)?;
    let (mut sum, mut total) = (0_u64, 0_u64);
    for (sample, weight) in samples.get(first..)?.iter().step_by(step).zip(&mix.weights) {
        sum = sum.checked_add(weight.checked_mul(u64::from(*sample))?)?;
        total = total.checked_add(*weight)?;
    }
    u8::try_from(sum.checked_add(total / 2)?.checked_div(total)?).ok()
}

/// A decoded PNG at its size in the square. Colours are multiplied by their opacity before they are
/// mixed, so that a clear pixel's colour, which nobody sees, doesn't show at the edges.
fn scaled(raster: &Raster, side: u32) -> Option<Picture> {
    let own = raster.size();
    let (width, height) = fitted(own.width(), own.height(), side)?;
    let samples = premultiplied(raster)?;

    let stride = usize::try_from(own.width()).ok()?.checked_mul(4)?;
    let across = mixes(own.width(), width)?;
    let mut narrow = Vec::with_capacity(
        across.len().checked_mul(4)?.checked_mul(usize::try_from(own.height()).ok()?)?,
    );
    for row in samples.chunks_exact(stride) {
        for mix in &across {
            for channel in 0..4 {
                narrow.push(mixed(row, channel, 4, mix)?);
            }
        }
    }
    let stride = across.len().checked_mul(4)?;
    let mut pixels = Vec::with_capacity(across.len().checked_mul(usize::try_from(height).ok()?)?);
    for mix in mixes(own.height(), height)? {
        for left in (0..stride).step_by(4) {
            let mut argb = [0; 4];
            for (channel, value) in (left..).zip(&mut argb) {
                *value = mixed(&narrow, channel, stride, &mix)?;
            }
            pixels.push(u32::from_be_bytes(argb));
        }
    }
    Some(Picture { width, height, pixels })
}

/// Opacity, red, green and blue for each pixel, the colours multiplied by the opacity.
fn premultiplied(raster: &Raster) -> Option<Vec<u8>> {
    let samples = raster.samples();
    let count = raster.channels().count();
    let mut out = Vec::with_capacity(samples.len().checked_div(count)?.checked_mul(4)?);
    for pixel in samples.chunks_exact(count) {
        let (alpha, [red, green, blue]) = match *pixel {
            [grey] => (255, [grey; 3]),
            [grey, alpha] => (alpha, [grey; 3]),
            [red, green, blue] => (255, [red, green, blue]),
            [red, green, blue, alpha] => (alpha, [red, green, blue]),
            _ => return None,
        };
        let shown = |colour: u8| {
            let product = u16::from(colour).checked_mul(u16::from(alpha))?;
            u8::try_from(product.checked_add(127)? / 255).ok()
        };
        out.extend([alpha, shown(red)?, shown(green)?, shown(blue)?]);
    }
    Some(out)
}
