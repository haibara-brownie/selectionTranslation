//! Generate all platform resources directly from three authored SVGs.
//! No desktop, installed fonts, OS image codecs or external binaries required.
#[path = "../../../src-tauri/src/icon_render.rs"]
mod raster;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

const APP: &[u8] = include_bytes!("../../../data/xyz.brownie.SelectionTranslation.svg");
const SMALL: &[u8] = include_bytes!("../../../data/tray-small.svg");
const MONO: &[u8] = include_bytes!("../../../data/tray-mono.svg");
const SIZES: [u32; 10] = [64, 16, 20, 24, 32, 40, 48, 96, 128, 256];

fn png(svg: &[u8], size: u32, inset: f32) -> Vec<u8> {
    raster::render(svg, size, inset)
        .expect("invalid brand asset")
        .encode_png()
        .unwrap()
}
fn application(size: u32) -> Vec<u8> {
    png(if size <= 32 { SMALL } else { APP }, size, 0.)
}
fn ico(images: &BTreeMap<u32, Vec<u8>>) -> Vec<u8> {
    // Tauri decodes the first entry for the WebView's native window icon.
    let mut bytes = vec![0, 0, 1, 0, SIZES.len() as u8, 0];
    let mut payload = Vec::new();
    for size in SIZES {
        let data = &images[&size];
        let offset = 6 + 16 * SIZES.len() + payload.len();
        bytes.extend([size as u8, size as u8, 0, 0, 1, 0, 32, 0]);
        bytes.extend((data.len() as u32).to_le_bytes());
        bytes.extend((offset as u32).to_le_bytes());
        payload.extend_from_slice(data);
    }
    bytes.extend(payload);
    bytes
}
// macOS IconServices can misread PNG-packed icp4/icp5 in the 1x slots.
// Native ic04/ic05 data is straight-alpha planar ARGB. Use literal runs
// (up to 128 bytes) to keep the tiny payloads deterministic and lossless.
fn mac_small(size: u32) -> Vec<u8> {
    let pixmap = raster::render(SMALL, size, 0.07).unwrap();
    let mut bytes = b"ARGB".to_vec();
    for channel in [3, 0, 1, 2] {
        for group in pixmap.pixels().chunks(128) {
            bytes.push((group.len() - 1) as u8);
            for px in group {
                let c = px.demultiply();
                bytes.push([c.red(), c.green(), c.blue(), c.alpha()][channel]);
            }
        }
    }
    bytes
}
fn icns() -> Vec<u8> {
    // Use both 1x and 2x entries. Keep the smaller artwork at 16/32 logical pt.
    let mut bytes = b"icns\0\0\0\0".to_vec();
    for (code, pt, ratio) in [
        ("ic04", 16, 1),
        ("ic11", 16, 2),
        ("ic05", 32, 1),
        ("ic12", 32, 2),
        ("ic07", 128, 1),
        ("ic13", 128, 2),
        ("ic08", 256, 1),
        ("ic14", 256, 2),
        ("ic09", 512, 1),
        ("ic10", 512, 2),
    ] {
        let data = if pt <= 32 && ratio == 1 {
            mac_small(pt)
        } else if pt <= 32 {
            png(SMALL, pt * ratio, 0.07)
        } else {
            png(APP, pt * ratio, 0.05)
        };
        bytes.extend(code.as_bytes());
        bytes.extend((data.len() as u32 + 8).to_be_bytes());
        bytes.extend(data);
    }
    let len = bytes.len() as u32;
    bytes[4..8].copy_from_slice(&len.to_be_bytes());
    bytes
}
fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let icons = root.join("src-tauri/icons");
    let proofs = root.join("target/review/brand");
    fs::create_dir_all(&proofs).unwrap();
    let check = std::env::args().any(|s| s == "--check");
    let emit = |path: PathBuf, bytes: &[u8]| {
        if check {
            assert!(
                fs::read(&path).is_ok_and(|data| data == bytes),
                "stale: {}",
                path.display()
            );
        } else {
            fs::write(&path, bytes).unwrap();
        }
    };
    let mut images = BTreeMap::new();
    for size in SIZES.into_iter().chain([512]) {
        let data = application(size);
        emit(icons.join(format!("{size}x{size}.png")), &data);
        images.insert(size, data);
    }
    emit(icons.join("icon.png"), &images[&512]);
    emit(icons.join("128x128@2x.png"), &images[&256]);
    for size in [30, 44, 71, 89, 107, 142, 150, 284, 310] {
        emit(
            icons.join(format!("Square{size}x{size}Logo.png")),
            &application(size),
        );
    }
    emit(icons.join("StoreLogo.png"), &application(50));
    emit(icons.join("icon.ico"), &ico(&images));
    emit(icons.join("icon.icns"), &icns());
    emit(root.join("data/tray-windows.png"), &images[&32]);
    for size in [16, 18, 20, 22, 24, 32, 36, 40, 44, 48, 64, 128, 256] {
        for (name, svg) in [("tray", SMALL), ("mono", MONO)] {
            fs::write(
                proofs.join(format!("{name}-{size}.png")),
                png(svg, size, 0.),
            )
            .unwrap();
        }
    }
    println!(
        "{} ICNS (10 slots), ICO (10 sizes), 23 platform PNGs and Windows tray",
        if check { "Verified" } else { "Wrote" }
    );
}
