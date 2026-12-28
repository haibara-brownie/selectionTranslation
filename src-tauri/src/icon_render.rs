//! Shared by the runtime templates and the deterministic offline exporter.
//! Small diagonals need area coverage. Filter premultiplied RGBA before converting
//! to straight alpha so that the edges composite cleanly on either menu theme.
use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg,
};

pub fn render(svg: &[u8], size: u32, inset: f32) -> Option<Pixmap> {
    let tree = usvg::Tree::from_data(svg, &usvg::Options::default()).ok()?;
    let factor = if size <= 128 {
        4
    } else if size <= 512 {
        2
    } else {
        1
    };
    let side = size * factor;
    let mut image = Pixmap::new(side, side)?;
    let offset = inset * side as f32;
    let scale = (side as f32 - 2. * offset) / tree.size().width();
    let transform = Transform::from_row(scale, 0., 0., scale, offset, offset);
    resvg::render(&tree, transform, &mut image.as_mut());
    if factor == 1 {
        return Some(image);
    }

    let mut out = Pixmap::new(size, size)?;
    let samples = factor * factor;
    for y in 0..size {
        for x in 0..size {
            let mut sums = [0u32; 4];
            for row in 0..factor {
                let start = (((y * factor + row) * side + x * factor) * 4) as usize;
                for pixel in image.data()[start..start + 4 * factor as usize]
                    .as_chunks::<4>()
                    .0
                {
                    for (channel, value) in sums.iter_mut().zip(pixel) {
                        *channel += u32::from(*value);
                    }
                }
            }
            let start = ((y * size + x) * 4) as usize;
            out.data_mut()[start..start + 4]
                .copy_from_slice(&sums.map(|n| ((n + samples / 2) / samples) as u8));
        }
    }
    Some(out)
}
