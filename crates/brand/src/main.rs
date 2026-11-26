//! Renders Wardlight's brand assets from the SVG sources.
//!
//! ```sh
//! python3 scripts/gen-icon-svg.py   # only after changing the icon geometry
//! cargo run -p wardlight-brand      # everything below
//! ```
//!
//! * `assets/brand/src/*.svg` -> `assets/brand/*.svg` with text converted to
//!   outlines (so the wordmark doesn't depend on Geist being installed).
//! * `assets/icon/icon-*.svg` -> macOS `.icns` (16-1024, @1x and @2x),
//!   Windows `.ico` (16, 24, 32, 48, 64, 256), Linux hicolor PNGs (16-512).
//!   Sizes up to 32 px use `icon-small.svg`, a heavier emblem without ticks.
//! * `assets/brand/sheet.svg` -> `assets/brand/sheet.png`, the contact sheet.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use resvg::{tiny_skia, usvg};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().expect("workspace root")
}

fn fontdb(root: &Path) -> Arc<usvg::fontdb::Database> {
    let mut db = usvg::fontdb::Database::new();
    db.load_system_fonts();
    // Geist ships with lumen; prefer it so the wordmark is set in the brand face.
    for dir in [root.join("../lumen/crates/lumen-text/fonts"), root.join("assets/fonts")] {
        if dir.is_dir() {
            db.load_fonts_dir(dir);
        }
    }
    Arc::new(db)
}

fn options(root: &Path, db: &Arc<usvg::fontdb::Database>, resources: &Path) -> usvg::Options<'static> {
    let _ = root;
    usvg::Options { resources_dir: Some(resources.to_path_buf()), fontdb: db.clone(), ..usvg::Options::default() }
}

/// Renders an SVG to a square `px` PNG (or to its own aspect at `px` width).
fn render(svg: &Path, width: u32, height: Option<u32>, opt: &usvg::Options) -> Res<tiny_skia::Pixmap> {
    let tree = usvg::Tree::from_data(&fs::read(svg)?, opt)?;
    let s = tree.size();
    let h = height.unwrap_or_else(|| (width as f32 * s.height() / s.width()).round() as u32);
    let mut pix = tiny_skia::Pixmap::new(width, h).ok_or("bad size")?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(width as f32 / s.width(), h as f32 / s.height()), &mut pix.as_mut());
    Ok(pix)
}

fn outline_brand(root: &Path, db: &Arc<usvg::fontdb::Database>) -> Res<()> {
    let src = root.join("assets/brand/src");
    for entry in fs::read_dir(&src)? {
        let path = entry?.path();
        if path.extension().and_then(|e| e.to_str()) != Some("svg") {
            continue;
        }
        let tree = usvg::Tree::from_data(&fs::read(&path)?, &options(root, db, &src))?;
        let out = root.join("assets/brand").join(path.file_name().unwrap());
        fs::write(&out, tree.to_string(&usvg::WriteOptions::default()))?;
        println!("outlined {}", out.strip_prefix(root)?.display());
    }
    Ok(())
}

fn icon_source(root: &Path, px: u32, platform: &str) -> PathBuf {
    if px <= 32 { root.join("assets/icon/icon-small.svg") } else { root.join(format!("assets/icon/icon-{platform}.svg")) }
}

fn macos(root: &Path, opt: &usvg::Options) -> Res<()> {
    use icns::IconType::*;
    let dir = root.join("assets/icon/macos");
    let set = dir.join("Wardlight.iconset");
    fs::create_dir_all(&set)?;
    let mut family = icns::IconFamily::new();
    let sizes = [
        ("icon_16x16", 16, RGBA32_16x16),
        ("icon_16x16@2x", 32, RGBA32_16x16_2x),
        ("icon_32x32", 32, RGBA32_32x32),
        ("icon_32x32@2x", 64, RGBA32_32x32_2x),
        ("icon_128x128", 128, RGBA32_128x128),
        ("icon_128x128@2x", 256, RGBA32_128x128_2x),
        ("icon_256x256", 256, RGBA32_256x256),
        ("icon_256x256@2x", 512, RGBA32_256x256_2x),
        ("icon_512x512", 512, RGBA32_512x512),
        ("icon_512x512@2x", 1024, RGBA32_512x512_2x),
    ];
    for (name, px, ty) in sizes {
        // @2x of 16 pt is 32 px but is shown at 16 pt, so it also gets the small emblem.
        let pt = if name.contains("@2x") { px / 2 } else { px };
        let src = if pt <= 32 { root.join("assets/icon/icon-small.svg") } else { root.join("assets/icon/icon-macos.svg") };
        let png = render(&src, px, Some(px), opt)?.encode_png()?;
        fs::write(set.join(format!("{name}.png")), &png)?;
        family.add_icon_with_type(&icns::Image::read_png(&png[..])?, ty)?;
    }
    family.write(fs::File::create(dir.join("Wardlight.icns"))?)?;
    println!("wrote assets/icon/macos/Wardlight.icns (+ iconset)");
    Ok(())
}

fn windows(root: &Path, opt: &usvg::Options) -> Res<()> {
    let dir = root.join("assets/icon/windows");
    fs::create_dir_all(&dir)?;
    let mut ico = ico::IconDir::new(ico::ResourceType::Icon);
    for px in [16, 24, 32, 48, 64, 256] {
        let png = render(&icon_source(root, px, "windows"), px, Some(px), opt)?.encode_png()?;
        ico.add_entry(ico::IconDirEntry::encode(&ico::IconImage::read_png(&png[..])?)?);
    }
    ico.write(fs::File::create(dir.join("wardlight.ico"))?)?;
    println!("wrote assets/icon/windows/wardlight.ico");
    Ok(())
}

fn linux(root: &Path, opt: &usvg::Options) -> Res<()> {
    let base = root.join("assets/icon/linux/hicolor");
    for px in [16, 24, 32, 48, 64, 128, 256, 512] {
        let dir = base.join(format!("{px}x{px}/apps"));
        fs::create_dir_all(&dir)?;
        render(&icon_source(root, px, "linux"), px, Some(px), opt)?.save_png(dir.join("wardlight.png"))?;
    }
    let scalable = base.join("scalable/apps");
    fs::create_dir_all(&scalable)?;
    fs::copy(root.join("assets/icon/icon-linux.svg"), scalable.join("wardlight.svg"))?;
    println!("wrote assets/icon/linux/hicolor/*/apps/wardlight.png");
    Ok(())
}

/// True-size rasters of the mark, for the contact sheet and app use.
fn mark_pngs(root: &Path, db: &Arc<usvg::fontdb::Database>) -> Res<()> {
    let brand = root.join("assets/brand");
    let out = brand.join("png");
    fs::create_dir_all(&out)?;
    let opt = options(root, db, &brand);
    for (name, px) in [
        ("mark-16", 16),
        ("mark-16-dark", 16),
        ("mark-16", 32),
        ("mark-16-dark", 32),
        ("mark", 64),
        ("mark-dark", 64),
        ("mark", 256),
        ("mark-dark", 256),
    ] {
        render(&brand.join(format!("{name}.svg")), px, Some(px), &opt)?.save_png(out.join(format!("{name}@{px}.png")))?;
    }
    for name in ["wordmark", "wordmark-dark"] {
        render(&brand.join(format!("{name}.svg")), 600, None, &opt)?.save_png(out.join(format!("{name}.png")))?;
    }
    println!("wrote assets/brand/png/*.png");
    Ok(())
}

fn sheet(root: &Path, db: &Arc<usvg::fontdb::Database>) -> Res<()> {
    let brand = root.join("assets/brand");
    let src = brand.join("sheet.svg");
    if !src.exists() {
        return Ok(());
    }
    let pix = render(&src, 2400, None, &options(root, db, &brand))?;
    pix.save_png(brand.join("sheet.png"))?;
    println!("wrote assets/brand/sheet.png");
    Ok(())
}

fn main() -> Res<()> {
    let root = root();
    let db = fontdb(&root);
    let icon_opt = options(&root, &db, &root.join("assets/icon"));
    outline_brand(&root, &db)?;
    macos(&root, &icon_opt)?;
    windows(&root, &icon_opt)?;
    linux(&root, &icon_opt)?;
    mark_pngs(&root, &db)?;
    sheet(&root, &db)?;
    Ok(())
}
