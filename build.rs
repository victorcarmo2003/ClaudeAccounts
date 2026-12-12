//! Renderiza assets/logo.svg em PNG/ICO e embute o ícone no .exe.
use std::{env, fs, path::PathBuf};

fn render(tree: &resvg::usvg::Tree, size: u32) -> resvg::tiny_skia::Pixmap {
    let mut pm = resvg::tiny_skia::Pixmap::new(size, size).unwrap();
    let s = size as f32 / tree.size().width();
    resvg::render(tree, resvg::tiny_skia::Transform::from_scale(s, s), &mut pm.as_mut());
    pm
}

/// Desfaz o alpha pré-multiplicado.
fn rgba(pm: &resvg::tiny_skia::Pixmap) -> Vec<u8> {
    pm.pixels().iter().flat_map(|p| {
        let c = p.demultiply();
        [c.red(), c.green(), c.blue(), c.alpha()]
    }).collect()
}

fn main() {
    println!("cargo:rerun-if-changed=assets/logo.svg");
    println!("cargo:rerun-if-changed=build.rs");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let svg = fs::read("assets/logo.svg").unwrap();
    let tree = resvg::usvg::Tree::from_data(&svg, &resvg::usvg::Options::default()).unwrap();

    // RGBA cru para a janela (64px) e para a bandeja (32px).
    fs::write(out.join("icon64.rgba"), rgba(&render(&tree, 64))).unwrap();
    fs::write(out.join("icon32.rgba"), rgba(&render(&tree, 32))).unwrap();

    // ICO com PNGs de vários tamanhos.
    let sizes = [16u32, 24, 32, 48, 64, 128, 256];
    let pngs: Vec<Vec<u8>> = sizes.iter().map(|&s| render(&tree, s).encode_png().unwrap()).collect();
    let mut ico = vec![0, 0, 1, 0];
    ico.extend((sizes.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * sizes.len() as u32;
    for (s, png) in sizes.iter().zip(&pngs) {
        let d = if *s >= 256 { 0 } else { *s as u8 };
        ico.extend([d, d, 0, 0, 1, 0, 32, 0]);
        ico.extend((png.len() as u32).to_le_bytes());
        ico.extend(offset.to_le_bytes());
        offset += png.len() as u32;
    }
    for p in &pngs {
        ico.extend(p);
    }
    let ico_path = out.join("icon.ico");
    fs::write(&ico_path, ico).unwrap();

    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon(ico_path.to_str().unwrap());
        res.set("ProductName", "Claude Accounts");
        res.set("FileDescription", "Claude Accounts");
        res.compile().unwrap();
    }
}
