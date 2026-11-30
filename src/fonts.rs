use crate::config::{Settings, read_limited};
use anyhow::{Context, Result, ensure};
use eframe::egui::{FontData, FontDefinitions, FontFamily};
use std::path::{Path, PathBuf};

pub struct InstalledFont {
    pub name: String,
    pub path: PathBuf,
}

pub fn installed_monospace() -> &'static [InstalledFont] {
    static FONTS: std::sync::OnceLock<Vec<InstalledFont>> = std::sync::OnceLock::new();
    FONTS.get_or_init(|| {
        let mut dirs = Vec::new();
        #[cfg(windows)]
        {
            if let Some(root) = std::env::var_os("WINDIR") {
                dirs.push(PathBuf::from(root).join("Fonts"));
            }
            if let Some(root) = std::env::var_os("LOCALAPPDATA") {
                dirs.push(PathBuf::from(root).join("Microsoft/Windows/Fonts"));
            }
        }
        #[cfg(not(windows))]
        {
            dirs.extend([
                PathBuf::from("/usr/share/fonts"),
                PathBuf::from("/System/Library/Fonts"),
                PathBuf::from("/Library/Fonts"),
            ]);
            if let Some(home) = std::env::var_os("HOME") {
                dirs.push(PathBuf::from(home).join(".local/share/fonts"));
            }
        }
        let mut fonts = Vec::new();
        // Bounded traversal; do not follow directory symlinks.
        while let Some(dir) = dirs.pop() {
            let Ok(entries) = std::fs::read_dir(dir) else {
                continue;
            };
            for entry in entries.flatten().take(4096) {
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                let path = entry.path();
                if kind.is_dir() {
                    dirs.push(path);
                    continue;
                }
                if !kind.is_file()
                    || !path.extension().is_some_and(|ext| {
                        matches!(
                            ext.to_string_lossy().to_ascii_lowercase().as_str(),
                            "ttf" | "otf" | "ttc"
                        )
                    })
                {
                    continue;
                }
                let Ok(bytes) = read_limited(&path, 64 * 1024 * 1024) else {
                    continue;
                };
                let Ok(face) = ttf_parser::Face::parse(&bytes, 0) else {
                    continue;
                };
                if !face.is_monospaced() {
                    continue;
                }
                let name = face
                    .names()
                    .into_iter()
                    .filter(|name| name.name_id == ttf_parser::name_id::FULL_NAME)
                    .find_map(|name| name.to_string())
                    .unwrap_or_else(|| {
                        path.file_stem()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned()
                    });
                fonts.push(InstalledFont { name, path });
            }
        }
        fonts.sort_by_key(|font| font.name.to_lowercase());
        fonts.dedup_by(|a, b| a.path == b.path);
        fonts
    })
}

pub fn basic_definitions() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    for style in ["bold", "italic"] {
        fonts.families.insert(
            FontFamily::Name(style.into()),
            fonts.families[&FontFamily::Monospace].clone(),
        );
    }
    fonts
}

pub fn definitions(settings: &Settings) -> Result<FontDefinitions> {
    let mut fonts = basic_definitions();
    let regular = settings
        .font_path
        .clone()
        .or_else(|| system_font("regular"));
    let bold = settings
        .bold_font_path
        .clone()
        .or_else(|| system_font("bold"));
    let italic = settings
        .italic_font_path
        .clone()
        .or_else(|| system_font("italic"));
    if let Some(path) = regular {
        insert(&mut fonts, "terminal", &path, FontFamily::Monospace, true)?;
    }
    let base = fonts.families[&FontFamily::Monospace].clone();
    for (name, path) in [("bold", bold), ("italic", italic)] {
        let family = FontFamily::Name(name.into());
        fonts.families.insert(family.clone(), base.clone());
        if let Some(path) = path {
            insert(&mut fonts, name, &path, family, true)?;
        }
    }
    let mut fallbacks = settings.fallback_fonts.clone();
    if fallbacks.is_empty() {
        if let Some(path) = system_font("cjk") {
            fallbacks.push(path);
        }
        if let Some(path) = system_font("symbols") {
            fallbacks.push(path);
        }
        if let Some(path) = system_font("emoji") {
            fallbacks.push(path);
        }
    }
    for (i, path) in fallbacks.iter().enumerate() {
        let name = format!("fallback-{i}");
        insert(&mut fonts, &name, path, FontFamily::Monospace, false)?;
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .push(name.clone());
        for style in ["bold", "italic"] {
            fonts
                .families
                .get_mut(&FontFamily::Name(style.into()))
                .unwrap()
                .push(name.clone());
        }
    }
    Ok(fonts)
}

fn insert(
    fonts: &mut FontDefinitions,
    name: &str,
    path: &Path,
    family: FontFamily,
    first: bool,
) -> Result<()> {
    let bytes = read_limited(path, 64 * 1024 * 1024)?;
    ttf_parser::Face::parse(&bytes, 0)
        .with_context(|| format!("Fuente inválida {}", path.display()))?;
    ensure!(!bytes.is_empty(), "Fuente vacía");
    fonts
        .font_data
        .insert(name.into(), FontData::from_owned(bytes).into());
    let list = fonts.families.entry(family).or_default();
    if first {
        list.insert(0, name.into());
    } else {
        list.push(name.into());
    }
    Ok(())
}

fn system_font(kind: &str) -> Option<PathBuf> {
    #[cfg(windows)]
    let paths = match kind {
        "regular" => vec!["C:/Windows/Fonts/consola.ttf"],
        "bold" => vec!["C:/Windows/Fonts/consolab.ttf"],
        "italic" => vec!["C:/Windows/Fonts/consolai.ttf"],
        "cjk" => vec!["C:/Windows/Fonts/msgothic.ttc"],
        "symbols" => vec!["C:/Windows/Fonts/seguisym.ttf"],
        "emoji" => vec!["C:/Windows/Fonts/seguiemj.ttf"],
        _ => vec![],
    };
    #[cfg(target_os = "linux")]
    let paths = match kind {
        "regular" => vec!["/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf"],
        "bold" => vec!["/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf"],
        "italic" => vec!["/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Oblique.ttf"],
        "cjk" => vec!["/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc"],
        _ => vec![],
    };
    #[cfg(target_os = "macos")]
    let paths = match kind {
        "regular" => vec!["/System/Library/Fonts/Menlo.ttc"],
        "cjk" => vec!["/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc"],
        _ => vec![],
    };
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    let paths: Vec<&str> = Vec::new();
    paths.into_iter().map(PathBuf::from).find(|p| p.is_file())
}

pub fn shaping_paths(settings: &Settings) -> Vec<PathBuf> {
    let mut paths: Vec<_> = settings.font_path.iter().cloned().collect();
    paths.extend(settings.fallback_fonts.iter().cloned());
    paths.extend(system_font("emoji"));
    paths.extend(system_font("regular"));
    paths
}
