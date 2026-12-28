// SPDX-License-Identifier: GPL-3.0-or-later
//! App icons, all drawn from one brand SVG (`apps/lunarschem-web/icons/icon.svg`, the
//! LunarSchem mark from the LunarEDA site's brand folder):
//!
//! - the web app's PNG icons, staged by `cargo xtask web`;
//! - the desktop window icon (`apps/lunarschem-desktop/assets/icon-256.png`, and
//!   `icon-macos-256.png` for the macOS Dock) and the icon inside the Windows program (`icon.ico`
//!   beside them), committed and embedded in the binary;
//! - the installers' icons (PNG sizes, `icon.ico`, `icon.icns`), written by `cargo xtask icons`.
//!
//! Small sizes come from the bolder `icon-favicon.svg` beside it.
//!
//! The SVG is rasterized with `resvg`, so the PNGs always match the mark; nothing is drawn
//! by hand here.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use tiny_skia::{Color, Pixmap, Transform};

/// The brand SVG every icon is drawn from, relative to the repository root.
pub const BRAND_SVG: &str = "apps/lunarschem-web/icons/icon.svg";
/// The desktop window icon, relative to the repository root.
pub const WINDOW_ICON: &str = "apps/lunarschem-desktop/assets/icon-256.png";
/// The window icon macOS shows in the Dock, written next to [`WINDOW_ICON`].
pub const MACOS_WINDOW_ICON_NAME: &str = "icon-macos-256.png";
/// The icon inside the Windows program (`apps/lunarschem-desktop/build.rs`), written next to
/// [`WINDOW_ICON`].
pub const WINDOWS_PROGRAM_ICON_NAME: &str = "icon.ico";
/// Where `cargo xtask icons` writes the installers' icons by default.
pub const DEFAULT_PACKAGE_ICON_DIR: &str = "target/icons";

/// The tile colour of the mark, used to fill a maskable icon edge to edge.
const TILE_RGB: (u8, u8, u8) = (0x8e, 0xc0, 0x7c);
/// A maskable icon keeps its mark inside the central safe zone (a circle 80% across); the
/// mark's own margin keeps its drawing inside that at this scale.
const MASKABLE_SCALE: f32 = 0.85;
/// A macOS app icon draws its tile 824 px wide on a 1024 px canvas, leaving room for the
/// system's shadow; drawn edge to edge it looks larger than every other Dock icon (issue #8).
const MACOS_TILE_SCALE: f32 = 824.0 / 1024.0;
/// Up to this many pixels an icon is drawn from the mark's bolder favicon, if it has one.
const SMALL_PX: u32 = 32;
/// An SVG larger than this is not an icon.
const MAX_SVG_BYTES: u64 = 1024 * 1024;

/// Output specification for a staged PWA PNG icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IconSpec {
    pub filename: &'static str,
    pub size: u32,
    pub maskable: bool,
}

/// Complete set of raster PNG icons referenced by `manifest.webmanifest` and `index.html`.
pub const PWA_ICON_SPECS: &[IconSpec] = &[
    IconSpec {
        filename: "favicon-32.png",
        size: 32,
        maskable: false,
    },
    IconSpec {
        filename: "icon-192.png",
        size: 192,
        maskable: false,
    },
    IconSpec {
        filename: "icon-512.png",
        size: 512,
        maskable: false,
    },
    IconSpec {
        filename: "icon-maskable-512.png",
        size: 512,
        maskable: true,
    },
    IconSpec {
        filename: "apple-touch-icon-180.png",
        size: 180,
        maskable: true,
    },
];

/// PNG sizes written for the installers (the Linux packages pick from these).
const PACKAGE_PNG_SIZES: &[u32] = &[32, 64, 128, 256, 512, 1024];
/// Sizes inside `icon.ico` (Windows).
const ICO_SIZES: &[u32] = &[16, 24, 32, 48, 64, 128, 256];
/// Sizes inside the web page's `favicon.ico`.
const FAVICON_SIZES: &[u32] = &[16, 32, 48];
/// Entries inside `icon.icns` (macOS): the type code and the pixel size of its PNG.
const ICNS_ENTRIES: &[(&[u8; 4], u32)] = &[
    (b"icp4", 16),
    (b"icp5", 32),
    (b"icp6", 48),
    (b"ic07", 128),
    (b"ic08", 256),
    (b"ic09", 512),
    (b"ic10", 1024),
    (b"ic11", 32),
    (b"ic12", 64),
    (b"ic13", 256),
    (b"ic14", 512),
];

/// The drawings of a mark: as it is, bolder for small sizes, for maskable icons without the
/// tile's outline, and a bright mark on a dark tile for macOS.
pub struct IconTrees {
    pub plain: resvg::usvg::Tree,
    pub small: Option<resvg::usvg::Tree>,
    pub maskable: resvg::usvg::Tree,
    pub dark_plain: resvg::usvg::Tree,
    pub dark_small: Option<resvg::usvg::Tree>,
}

impl IconTrees {
    fn get(&self, size: u32, maskable: bool) -> &resvg::usvg::Tree {
        if maskable {
            return &self.maskable;
        }
        self.small
            .as_ref()
            .filter(|_| size <= SMALL_PX)
            .unwrap_or(&self.plain)
    }

    fn get_dark(&self, size: u32) -> &resvg::usvg::Tree {
        self.dark_small
            .as_ref()
            .filter(|_| size <= SMALL_PX)
            .unwrap_or(&self.dark_plain)
    }
}

/// The small version of an icon SVG: `icon-favicon.svg` for `icon.svg`.
fn favicon_of(path: &Path) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!("{stem}-favicon.svg"))
}

fn read_svg(path: &Path) -> Result<String, String> {
    let len = fs::metadata(path)
        .map_err(|e| format!("cannot read `{}`: {e}", path.display()))?
        .len();
    if len > MAX_SVG_BYTES {
        return Err(format!("`{}` is too large for an icon", path.display()));
    }
    fs::read_to_string(path).map_err(|e| format!("cannot read `{}`: {e}", path.display()))
}

/// Read and parse an icon SVG, and its favicon if there is one beside it.
pub fn load_svg(path: &Path) -> Result<IconTrees, String> {
    let text = read_svg(path)?;
    let favicon = favicon_of(path);
    let parse = |text: &str| {
        resvg::usvg::Tree::from_data(text.as_bytes(), &resvg::usvg::Options::default())
            .map_err(|e| format!("`{}` is not a usable SVG: {e}", path.display()))
    };
    let small_text = if favicon.is_file() {
        Some(read_svg(&favicon)?)
    } else {
        None
    };
    Ok(IconTrees {
        plain: parse(&text)?,
        small: small_text.as_deref().map(parse).transpose()?,
        maskable: parse(&without_tile_outline(&text))?,
        dark_plain: parse(&on_dark_tile(&text))?,
        dark_small: small_text
            .as_deref()
            .map(|t| parse(&on_dark_tile(t)))
            .transpose()?,
    })
}

/// `text` with the brand's tile colour (`#8ec07c`) and dark ink (`#1d2021`) swapped: a bright mark on a
/// dark tile.
fn on_dark_tile(text: &str) -> String {
    const SENTINEL: &str = "__LUNARSCHEM_TILE_TMP__";
    text.replace("#8ec07c", SENTINEL)
        .replace("#1d2021", "#8ec07c")
        .replace(SENTINEL, "#1d2021")
}

/// `text` with the `stroke` and `stroke-width` of its first `<rect>` (the tile) removed.
fn without_tile_outline(text: &str) -> String {
    let Some(start) = text.find("<rect") else {
        return text.to_owned();
    };
    let Some(len) = text.get(start..).and_then(|rest| rest.find('>')) else {
        return text.to_owned();
    };
    let tag = text.get(start..start + len).unwrap_or_default();
    let mut kept = tag.to_owned();
    for name in [" stroke-width=\"", " stroke=\""] {
        if let Some(at) = kept.find(name) {
            let value_start = at + name.len();
            if let Some(end) = kept.get(value_start..).and_then(|v| v.find('"')) {
                kept.replace_range(at..value_start + end + 1, "");
            }
        }
    }
    format!(
        "{}{}{}",
        text.get(..start).unwrap_or_default(),
        kept,
        text.get(start + len..).unwrap_or_default()
    )
}

/// Draw the mark as a `size` x `size` PNG. A maskable icon is filled with the tile colour
/// edge to edge and keeps the mark inside the safe zone.
pub fn render_png(trees: &IconTrees, size: u32, maskable: bool) -> Result<Vec<u8>, String> {
    let scale = if maskable { MASKABLE_SCALE } else { 1.0 };
    render_scaled(trees.get(size, maskable), size, scale, maskable)
}

/// Draw the bright mark on the dark tile as a `size` x `size` PNG on the macOS icon grid, with
/// transparent room around the tile.
///
/// macOS shows this one icon in every appearance. In Dark Mode it darkens a light icon by itself, which
/// leaves dark ink on a nearly black tile (issue #37); a dark one it keeps as it is.
pub fn render_macos_png(trees: &IconTrees, size: u32) -> Result<Vec<u8>, String> {
    render_scaled(trees.get_dark(size), size, MACOS_TILE_SCALE, false)
}

/// Draw `tree` centred, `scale` of `size` across, over the tile colour when `filled`.
fn render_scaled(
    tree: &resvg::usvg::Tree,
    size: u32,
    scale: f32,
    filled: bool,
) -> Result<Vec<u8>, String> {
    if size == 0 || size > 4096 {
        return Err(format!("icon size {size} is out of range"));
    }
    let mut pixmap =
        Pixmap::new(size, size).ok_or_else(|| format!("cannot allocate a {size} px icon"))?;
    if filled {
        let (r, g, b) = TILE_RGB;
        pixmap.fill(Color::from_rgba8(r, g, b, 255));
    }
    let view = tree.size();
    let longest = view.width().max(view.height());
    if !longest.is_finite() || longest <= 0.0 {
        return Err("the icon SVG has no size".to_owned());
    }
    let side = size as f32 * scale;
    let factor = side / longest;
    let dx = (size as f32 - view.width() * factor) * 0.5;
    let dy = (size as f32 - view.height() * factor) * 0.5;
    resvg::render(
        tree,
        Transform::from_row(factor, 0.0, 0.0, factor, dx, dy),
        &mut pixmap.as_mut(),
    );
    pixmap
        .encode_png()
        .map_err(|e| format!("cannot encode a {size} px icon: {e}"))
}

/// Copy the SVG and write the PWA PNGs into `icons_dir` (used by `cargo xtask web`).
pub fn stage_icons(source_svg: &Path, icons_dir: &Path) -> Result<Vec<PathBuf>, String> {
    let trees = load_svg(source_svg)?;
    fs::create_dir_all(icons_dir)
        .map_err(|err| format!("failed to create `{}`: {err}", icons_dir.display()))?;

    let mut written = Vec::new();
    for (source, name) in [
        (source_svg.to_path_buf(), "icon.svg"),
        (favicon_of(source_svg), "favicon.svg"),
    ] {
        let dest = icons_dir.join(name);
        fs::copy(&source, &dest).map_err(|err| {
            format!(
                "failed to copy `{}` to `{}`: {err}",
                source.display(),
                dest.display()
            )
        })?;
        written.push(dest);
    }
    for spec in PWA_ICON_SPECS {
        let png_bytes = render_png(&trees, spec.size, spec.maskable)?;
        let out_path = icons_dir.join(spec.filename);
        write(&out_path, &png_bytes)?;
        written.push(out_path);
    }
    Ok(written)
}

/// Write the page's `favicon.ico`, which a browser that takes none of the linked icons asks for.
pub fn stage_favicon(source_svg: &Path, out_dir: &Path) -> Result<(), String> {
    let trees = load_svg(source_svg)?;
    let bytes = render_ico(&trees, FAVICON_SIZES)?;
    write(&out_dir.join("favicon.ico"), &bytes)
}

/// An icon file with each of `sizes` in it.
fn render_ico(trees: &IconTrees, sizes: &[u32]) -> Result<Vec<u8>, String> {
    let sizes: Vec<(u32, Vec<u8>)> = sizes
        .iter()
        .map(|&s| render_png(trees, s, false).map(|png| (s, png)))
        .collect::<Result<_, _>>()?;
    ico_bytes(&sizes)
}

/// Write the installers' icons into `out_dir`: `icon-<size>.png`, `icon.ico` and
/// `icon.icns`.
pub fn write_package_icons(trees: &IconTrees, out_dir: &Path) -> Result<Vec<PathBuf>, String> {
    fs::create_dir_all(out_dir)
        .map_err(|err| format!("failed to create `{}`: {err}", out_dir.display()))?;
    let mut written = Vec::new();
    for &size in PACKAGE_PNG_SIZES {
        let path = out_dir.join(format!("icon-{size}.png"));
        write(&path, &render_png(trees, size, false)?)?;
        written.push(path);
    }
    let path = out_dir.join("icon.ico");
    write(&path, &render_ico(trees, ICO_SIZES)?)?;
    written.push(path);

    let icns: Vec<(&[u8; 4], Vec<u8>)> = ICNS_ENTRIES
        .iter()
        .map(|&(code, s)| render_macos_png(trees, s).map(|png| (code, png)))
        .collect::<Result<_, _>>()?;
    let path = out_dir.join("icon.icns");
    write(&path, &icns_bytes(&icns)?)?;
    written.push(path);
    Ok(written)
}

/// An `.ico` file holding PNG images (read by Windows Vista and later).
fn ico_bytes(images: &[(u32, Vec<u8>)]) -> Result<Vec<u8>, String> {
    let count = u16::try_from(images.len()).map_err(|_| "too many ICO images".to_owned())?;
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes()); // reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // type: icon
    out.extend_from_slice(&count.to_le_bytes());
    let mut offset = 6 + 16 * images.len();
    for (size, png) in images {
        // 256 is written as 0 in the one-byte width and height.
        let side = u8::try_from(*size).unwrap_or(0);
        let len = u32::try_from(png.len()).map_err(|_| "ICO image too large".to_owned())?;
        let at = u32::try_from(offset).map_err(|_| "ICO file too large".to_owned())?;
        out.extend_from_slice(&[side, side, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes()); // colour planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&at.to_le_bytes());
        offset += png.len();
    }
    for (_, png) in images {
        out.extend_from_slice(png);
    }
    Ok(out)
}

/// An `.icns` file holding PNG images, one entry per type code.
fn icns_bytes(entries: &[(&[u8; 4], Vec<u8>)]) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    for (code, png) in entries {
        let len = u32::try_from(png.len() + 8).map_err(|_| "ICNS image too large".to_owned())?;
        body.extend_from_slice(*code);
        body.extend_from_slice(&len.to_be_bytes());
        body.extend_from_slice(png);
    }
    let total = u32::try_from(body.len() + 8).map_err(|_| "ICNS file too large".to_owned())?;
    let mut out = Vec::with_capacity(body.len() + 8);
    out.extend_from_slice(b"icns");
    out.extend_from_slice(&total.to_be_bytes());
    out.extend_from_slice(&body);
    Ok(out)
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    fs::write(path, bytes).map_err(|err| format!("failed to write `{}`: {err}", path.display()))
}

/// `cargo xtask icons [--svg <file>] [--window <png>] [--out <dir>]`: write the desktop
/// window icon and the installers' icons from the brand SVG.
pub fn run_icons(args: &[String]) -> ExitCode {
    match icons_command(args) {
        Ok(written) => {
            for path in written {
                println!("wrote {}", path.display());
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("xtask icons error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn icons_command(args: &[String]) -> Result<Vec<PathBuf>, String> {
    let mut svg = PathBuf::from(BRAND_SVG);
    let mut window = Some(PathBuf::from(WINDOW_ICON));
    let mut out = PathBuf::from(DEFAULT_PACKAGE_ICON_DIR);
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let mut value = || {
            iter.next()
                .map(PathBuf::from)
                .ok_or_else(|| format!("missing value after `{arg}`"))
        };
        match arg.as_str() {
            "--svg" => svg = value()?,
            "--window" => window = Some(value()?),
            "--no-window" => window = None,
            "--out" => out = value()?,
            "-h" | "--help" => {
                println!(
                    "cargo xtask icons [--svg <file>] [--window <png> | --no-window] [--out <dir>]\n\n\
                     Draws the desktop window icon (default {WINDOW_ICON}) and the installers'\n\
                     icons (default {DEFAULT_PACKAGE_ICON_DIR}) from the brand SVG (default {BRAND_SVG})."
                );
                return Ok(Vec::new());
            }
            other => return Err(format!("unknown argument `{other}`")),
        }
    }
    let trees = load_svg(&svg)?;
    let mut written = Vec::new();
    if let Some(window) = window {
        if let Some(dir) = window.parent().filter(|d| !d.as_os_str().is_empty()) {
            fs::create_dir_all(dir)
                .map_err(|err| format!("failed to create `{}`: {err}", dir.display()))?;
        }
        write(&window, &render_png(&trees, 256, false)?)?;
        let macos = window.with_file_name(MACOS_WINDOW_ICON_NAME);
        write(&macos, &render_macos_png(&trees, 256)?)?;
        let windows = window.with_file_name(WINDOWS_PROGRAM_ICON_NAME);
        write(&windows, &render_ico(&trees, ICO_SIZES)?)?;
        written.push(window);
        written.push(macos);
        written.push(windows);
    }
    written.extend(write_package_icons(&trees, &out)?);
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG_SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];

    fn brand_tree() -> Result<IconTrees, String> {
        load_svg(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join(BRAND_SVG),
        )
    }

    fn png_size(png: &[u8]) -> Option<(u32, u32)> {
        let w = png.get(16..20)?.try_into().ok().map(u32::from_be_bytes)?;
        let h = png.get(20..24)?.try_into().ok().map(u32::from_be_bytes)?;
        Some((w, h))
    }

    #[test]
    fn all_pwa_icon_specs_render_valid_deterministic_pngs() -> Result<(), String> {
        let trees = brand_tree()?;
        for spec in PWA_ICON_SPECS {
            let first = render_png(&trees, spec.size, spec.maskable)?;
            let second = render_png(&trees, spec.size, spec.maskable)?;
            assert_eq!(
                first, second,
                "icon {} must be deterministic",
                spec.filename
            );
            assert_eq!(first.get(..8), Some(&PNG_SIGNATURE[..]));
            assert_eq!(png_size(&first), Some((spec.size, spec.size)));
        }
        Ok(())
    }

    /// The installers read these files as Windows and macOS do: the directory of an `.ico`
    /// and the entries of an `.icns` must point at whole PNGs of the stated sizes.
    #[test]
    fn ico_and_icns_hold_every_size_as_a_png() -> Result<(), String> {
        let trees = brand_tree()?;
        let dir = std::env::temp_dir().join(format!("lunarschem_icons_{}", std::process::id()));
        write_package_icons(&trees, &dir)?;

        let ico = fs::read(dir.join("icon.ico")).map_err(|e| e.to_string())?;
        assert_eq!(ico.get(..4), Some(&[0u8, 0, 1, 0][..]));
        assert_eq!(
            ico.get(4..6),
            Some(&(ICO_SIZES.len() as u16).to_le_bytes()[..])
        );
        for (i, &size) in ICO_SIZES.iter().enumerate() {
            let entry = ico.get(6 + 16 * i..6 + 16 * (i + 1)).ok_or("short ICO")?;
            let len = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
            let at = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
            let png = ico.get(at..at + len).ok_or("ICO entry out of range")?;
            assert_eq!(png_size(png), Some((size, size)));
        }

        let icns = fs::read(dir.join("icon.icns")).map_err(|e| e.to_string())?;
        assert_eq!(icns.get(..4), Some(&b"icns"[..]));
        let total = u32::from_be_bytes([icns[4], icns[5], icns[6], icns[7]]) as usize;
        assert_eq!(total, icns.len());
        let mut at = 8;
        for &(code, size) in ICNS_ENTRIES {
            assert_eq!(icns.get(at..at + 4), Some(&code[..]));
            let len = icns.get(at + 4..at + 8).ok_or("short ICNS")?;
            let len = u32::from_be_bytes([len[0], len[1], len[2], len[3]]) as usize;
            let png = icns
                .get(at + 8..at + len)
                .ok_or("ICNS entry out of range")?;
            assert_eq!(png_size(png), Some((size, size)));
            at += len;
        }
        assert_eq!(at, icns.len());
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    /// macOS darkens a light tile in Dark Mode until the mark can hardly be seen (issue #37).
    #[test]
    fn the_macos_icon_has_the_dark_tile_and_the_others_the_green_one() -> Result<(), String> {
        let trees = brand_tree()?;
        // Between the round mark and the lower edge of the tile, `scale` of the picture wide.
        let tile = |png: &[u8], scale: f32| -> Result<[u8; 3], String> {
            let pixmap = Pixmap::decode_png(png).map_err(|e| e.to_string())?;
            let y = pixmap.height() as f32 * (0.5 + 0.44 * scale);
            let pixel = pixmap.pixel(pixmap.width() / 2, y as u32);
            let pixel = pixel.ok_or("no pixel")?;
            Ok([pixel.red(), pixel.green(), pixel.blue()])
        };
        let (dark, green) = ([0x1d, 0x20, 0x21], [0x8e, 0xc0, 0x7c]);
        for size in [256, 1024] {
            let macos = render_macos_png(&trees, size)?;
            assert_eq!(tile(&macos, MACOS_TILE_SCALE)?, dark);
            assert_eq!(tile(&render_png(&trees, size, false)?, 1.0)?, green);
        }
        let assets = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join(WINDOW_ICON);
        let macos = assets.with_file_name(MACOS_WINDOW_ICON_NAME);
        let read = |path: &Path| fs::read(path).map_err(|e| e.to_string());
        assert_eq!(tile(&read(&macos)?, MACOS_TILE_SCALE)?, dark);
        assert_eq!(tile(&read(&assets)?, 1.0)?, green);
        Ok(())
    }
}
