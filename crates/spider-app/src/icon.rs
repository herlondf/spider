//! The app icon: a violet and magenta spider, drawn from `assets/spider.svg`.

use resvg::{tiny_skia, usvg};

/// The icon as SVG source.
pub const SVG: &[u8] = include_bytes!("../assets/spider.svg");

/// Icon pixels as RGBA (not premultiplied), `size` x `size`.
pub fn rgba(size: u32) -> Vec<u8> {
    let tree = usvg::Tree::from_data(SVG, &usvg::Options::default()).expect("valid icon SVG");
    let mut pixmap = tiny_skia::Pixmap::new(size, size).expect("non-zero icon size");
    // A small margin so the legs do not touch the edges of the window icon.
    let inner = size as f32 * 0.92;
    let scale = inner / tree.size().width().max(tree.size().height());
    let offset = (size as f32 - inner) / 2.0;
    let transform = tiny_skia::Transform::from_scale(scale, scale).post_translate(offset, offset);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    pixmap
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn has_transparent_corners_and_opaque_center() {
        let size = 64;
        let px = super::rgba(size);
        assert_eq!(px.len(), (size * size * 4) as usize);
        assert_eq!(px[3], 0, "corner is transparent");
        // The body of the spider sits a little below the middle.
        let (x, y) = (size / 2, size * 5 / 8);
        assert_eq!(px[((y * size + x) * 4 + 3) as usize], 255);
    }

    /// Writes the PNG used by the Linux desktop entry and the packages:
    /// `cargo test -p spider export_icon -- --ignored`.
    #[test]
    #[ignore]
    fn export_icon() {
        let size = 256;
        let img = image::RgbaImage::from_raw(size, size, super::rgba(size)).unwrap();
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../packaging/linux/spider.png"
        );
        img.save(path).unwrap();
    }
}
