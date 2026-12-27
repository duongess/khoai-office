use eframe::egui::{self, FontData, FontDefinitions, FontFamily};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextStyle {
    pub color: Option<[u8; 3]>,
    pub bg_color: Option<[u8; 3]>,
    pub size: Option<f32>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub align: TextAlign,
    pub font_family: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextRun {
    pub text: String,
    pub style: TextStyle,
}

pub fn rgb(value: &str) -> Option<[u8; 3]> {
    let value = value.trim_start_matches('#');
    if value.len() != 6 {
        return None;
    }
    Some([
        u8::from_str_radix(&value[0..2], 16).ok()?,
        u8::from_str_radix(&value[2..4], 16).ok()?,
        u8::from_str_radix(&value[4..6], 16).ok()?,
    ])
}

pub fn mapped_family(name: &str) -> &str {
    match name.trim().to_ascii_lowercase().as_str() {
        "times new roman" | "liberation serif" => "Liberation Serif",
        "arial" | "liberation sans" => "Liberation Sans",
        "calibri" | "carlito" => "Carlito",
        "cambria" | "caladea" => "Caladea",
        "courier new" | "liberation mono" => "Liberation Mono",
        "noto sans" => "Noto Sans",
        _ => "Noto Sans",
    }
}

pub fn font_family(style: &TextStyle) -> FontFamily {
    let family = style
        .font_family
        .as_deref()
        .map(mapped_family)
        .unwrap_or("Noto Sans");
    let suffix = match (style.bold, style.italic) {
        (true, true) => " Bold Italic",
        (true, false) => " Bold",
        (false, true) => " Italic",
        _ => "",
    };
    FontFamily::Name(format!("{family}{suffix}").into())
}

pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let families = [
        (
            "Liberation Serif",
            &["liberation2", "liberation"][..],
            "LiberationSerif",
        ),
        (
            "Liberation Sans",
            &["liberation2", "liberation"][..],
            "LiberationSans",
        ),
        (
            "Liberation Mono",
            &["liberation2", "liberation"][..],
            "LiberationMono",
        ),
        ("Carlito", &["crosextra"][..], "Carlito"),
        ("Caladea", &["crosextra"][..], "Caladea"),
        ("Noto Sans", &["noto"][..], "NotoSans"),
    ];
    for (family, directories, file_stem) in families {
        let mut loaded = Vec::new();
        for (suffix, file_suffix) in [
            ("", "Regular"),
            (" Bold", "Bold"),
            (" Italic", "Italic"),
            (" Bold Italic", "BoldItalic"),
        ] {
            let bytes = directories.iter().find_map(|dir| {
                std::fs::read(format!(
                    "/usr/share/fonts/truetype/{dir}/{file_stem}-{file_suffix}.ttf"
                ))
                .ok()
            });
            if let Some(bytes) = bytes {
                let key = format!("{family}{suffix}");
                fonts
                    .font_data
                    .insert(key.clone(), FontData::from_owned(bytes).into());
                loaded.push(key);
            }
        }
        if let Some(regular) = loaded.first().cloned() {
            for suffix in ["", " Bold", " Italic", " Bold Italic"] {
                let key = format!("{family}{suffix}");
                let chosen = if loaded.contains(&key) {
                    key.clone()
                } else {
                    regular.clone()
                };
                fonts
                    .families
                    .insert(FontFamily::Name(key.into()), vec![chosen]);
            }
            if family == "Noto Sans" {
                fonts
                    .families
                    .entry(FontFamily::Proportional)
                    .or_default()
                    .insert(0, regular);
            }
        }
    }
    // Keep egui's Unicode fallback for installations without these font packages.
    let fallback = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    for family in [
        "Liberation Serif",
        "Liberation Sans",
        "Liberation Mono",
        "Carlito",
        "Caladea",
        "Noto Sans",
    ] {
        for suffix in ["", " Bold", " Italic", " Bold Italic"] {
            let key = FontFamily::Name(format!("{family}{suffix}").into());
            let entry = fonts
                .families
                .entry(key)
                .or_insert_with(|| fallback.clone());
            for font in &fallback {
                if !entry.contains(font) {
                    entry.push(font.clone());
                }
            }
        }
    }
    let unicode_fallbacks = [
        (
            "Noto Sans Symbols 2",
            "/usr/share/fonts/truetype/noto/NotoSansSymbols2-Regular.ttf",
        ),
        (
            "Noto Sans Symbols",
            "/usr/share/fonts/truetype/noto/NotoSansSymbols-Regular.ttf",
        ),
        (
            "Noto Sans Math",
            "/usr/share/fonts/truetype/noto/NotoSansMath-Regular.ttf",
        ),
        (
            "DejaVu Sans",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ),
    ];
    let mut loaded_fallbacks = Vec::new();
    for (name, path) in unicode_fallbacks {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert(name.into(), FontData::from_owned(bytes).into());
            loaded_fallbacks.push(name.into());
        }
    }
    for family in fonts.families.values_mut() {
        for fallback in &loaded_fallbacks {
            if !family.contains(fallback) {
                family.push(fallback.clone());
            }
        }
    }
    ctx.set_fonts(fonts);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn maps_office_fonts_and_rejects_invalid_colors() {
        assert_eq!(mapped_family("Calibri"), "Carlito");
        assert_eq!(mapped_family("Times New Roman"), "Liberation Serif");
        assert_eq!(rgb("A0b1C2"), Some([160, 177, 194]));
        assert_eq!(rgb("auto"), None);
    }
}
