//! Icons. They are drawn from small outlines at the size each screen needs, so they stay
//! sharp at any scale and look the same on Windows and Linux.

use super::is_dark;
use image::imageops::FilterType;
use wxdragon::prelude::*;

const PROGRAM: &[u8] = include_bytes!("../../assets/icon.png");
const PHOTO: &[u8] = include_bytes!("../../assets/photo.jpg");

fn picture(data: &[u8], size: u32) -> Option<Bitmap> {
    let picture = image::load_from_memory(data).ok()?.resize(size, size, FilterType::Lanczos3).to_rgba8();
    Bitmap::from_rgba(&picture, picture.width(), picture.height())
}

pub fn program_icon(size: i32) -> Option<Bitmap> {
    picture(PROGRAM, size as u32)
}

pub fn photo(size: i32) -> Option<Bitmap> {
    picture(PHOTO, size as u32)
}

/// The QR code on white with a wide margin: scanners need the light edge, also in dark mode.
pub fn qr_code(text: &str, size: i32) -> Option<Bitmap> {
    let code = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Medium).ok()?;
    let modules = code.size() + 8;
    let scale = (size / modules).max(1);
    let side = modules * scale;
    let mut pixels = Vec::with_capacity((side * side * 4) as usize);
    for y in 0..side {
        for x in 0..side {
            let shade = if code.get_module(x / scale - 4, y / scale - 4) { 0 } else { 255 };
            pixels.extend([shade, shade, shade, 255]);
        }
    }
    Bitmap::from_rgba(&pixels, side as u32, side as u32)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Add,
    Open,
    Export,
    Properties,
    Trash,
    Restore,
    Delete,
    Lock,
    AllFiles,
    Recent,
    Drive,
    Warning,
}

fn outline(icon: Icon) -> &'static str {
    match icon {
        Icon::Add => r#"<path d="M12 4v16M4 12h16"/>"#,
        Icon::Open => r#"<path d="M14 4h6v6M20 4l-9 9M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5"/>"#,
        Icon::Export => r#"<path d="M12 3v12M7 10l5 5 5-5M4 17v3a1 1 0 0 0 1 1h14a1 1 0 0 0 1-1v-3"/>"#,
        Icon::Properties => r#"<circle cx="12" cy="12" r="9"/><path d="M12 11v6M12 7v.6"/>"#,
        Icon::Trash => r#"<path d="M4 6h16M9 6V4a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v2M6 6l1 14a1 1 0 0 0 1 1h8a1 1 0 0 0 1-1l1-14M10 10v7M14 10v7"/>"#,
        Icon::Restore => r#"<path d="M9 5L4 10l5 5M4 10h10a5.5 5.5 0 0 1 0 11h-4"/>"#,
        Icon::Delete => r#"<path d="M6 6l12 12M18 6L6 18"/>"#,
        Icon::Lock => r#"<path d="M6 11h12a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1v-8a1 1 0 0 1 1-1zM8 11V7a4 4 0 0 1 8 0v4"/>"#,
        Icon::AllFiles => r#"<path d="M3 19V6a1 1 0 0 1 1-1h5l2.5 3H20a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1z"/>"#,
        Icon::Recent => r#"<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3.5 2"/>"#,
        Icon::Drive => r#"<path d="M7 9h10v11a1 1 0 0 1-1 1H8a1 1 0 0 1-1-1zM9 9V3h6v6M11 5.5v.6M13 5.5v.6"/>"#,
        Icon::Warning => r#"<path d="M12 4L2.5 20h19zM12 10v5M12 17.4v.4"/>"#,
    }
}

fn svg(body: &str, box_size: i32) -> String {
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{box_size}" height="{box_size}" viewBox="0 0 {box_size} {box_size}">{body}</svg>"#)
}

/// `size` is unscaled; the toolkit picks the right version for each screen.
pub fn icon(icon: Icon, size: i32) -> BitmapBundle {
    let color = match (icon, is_dark()) {
        (Icon::Warning, true) => "#f2c14e",
        (Icon::Warning, false) => "#a15c00",
        (Icon::AllFiles, true) => "#e0b35a",
        (Icon::AllFiles, false) => "#b07a10",
        (_, true) => "#e4e6ea",
        (_, false) => "#3a4250",
    };
    let body = format!(
        r#"<g fill="none" stroke="{color}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">{}</g>"#,
        outline(icon)
    );
    BitmapBundle::from_svg_text(&svg(&body, 24), Size::new(size, size)).unwrap_or_default()
}

/// A page with a colored label. The letters are drawn as strokes, 32 units to a side.
pub fn document(category: &str, size: i32) -> BitmapBundle {
    let (color, letters) = match category {
        "PDFs" => ("#c8302c", "M6 23.5v-7h2.4a2 2 0 0 1 0 4H6M13.4 16.5v7h1.6a3.5 3.5 0 0 0 0-7zM22 23.5v-7h4M22 20h3.2"),
        "Word Documents" => ("#2b62cc", "M10.5 16.5l2.2 7 3.3-7 3.3 7 2.2-7"),
        "Spreadsheets" => ("#1c7a42", "M12.5 16.5l7 7M19.5 16.5l-7 7"),
        "Presentations" => ("#c8561c", "M13 23.5v-7h3.6a2.2 2.2 0 0 1 0 4.4H13"),
        _ => ("#606876", "M7 18h18M7 22h12"),
    };
    let body = format!(
        concat!(
            r##"<path d="M6 1.5h14L26.5 8v22.5H6z" fill="#fcfcfd" stroke="#8a92a0" stroke-width="1.2" stroke-linejoin="round"/>"##,
            r##"<path d="M20 1.5V8h6.5" fill="none" stroke="#8a92a0" stroke-width="1.2" stroke-linejoin="round"/>"##,
            r#"<rect x="2" y="13" width="28" height="14" rx="1.8" fill="{}"/>"#,
            r##"<path d="{}" fill="none" stroke="#ffffff" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/>"##
        ),
        color, letters
    );
    BitmapBundle::from_svg_text(&svg(&body, 32), Size::new(size, size)).unwrap_or_default()
}

/// The folder list's pictures by folder name.
pub fn folder(name: &str, size: i32) -> BitmapBundle {
    match name {
        super::window::ALL => icon(Icon::AllFiles, size),
        super::window::RECENT => icon(Icon::Recent, size),
        super::window::TRASH => icon(Icon::Trash, size),
        category => document(category, size),
    }
}

/// Lists want fixed bitmaps, so these are made for the window's own scale.
pub fn image_list(window: &dyn WxWidget, size: i32, bundles: &[BitmapBundle]) -> ImageList {
    let side = window.from_dip_int(size);
    let list = ImageList::new(side, side, false, bundles.len() as i32);
    for bundle in bundles {
        if let Some(bitmap) = bundle.get_bitmap(Size::new(side, side)) {
            list.add_bitmap(&bitmap);
        }
    }
    list
}
