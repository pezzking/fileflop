//! Fileflop's own logo: the folder with the "F" on a rounded tile, one picture for each theme (assets/brand).
//! A picture an admin uploaded on the Branding page is shown instead of these (`FileflopApp::follow_looks`).

use eframe::egui;

/// The tile of a theme, as a PNG of 192 pixels; a theme without one of its own gets Fileflop Night's.
fn png(theme: &str) -> &'static [u8] {
    match theme {
        "abyss" => include_bytes!("../../../assets/brand/abyss/app-icon-192.png"),
        "dark" => include_bytes!("../../../assets/brand/dark/app-icon-192.png"),
        "dune" => include_bytes!("../../../assets/brand/dune/app-icon-192.png"),
        "ember" => include_bytes!("../../../assets/brand/ember/app-icon-192.png"),
        "evergreen" => include_bytes!("../../../assets/brand/evergreen/app-icon-192.png"),
        "fileflop-day" => include_bytes!("../../../assets/brand/fileflop-day/app-icon-192.png"),
        "graphite" => include_bytes!("../../../assets/brand/graphite/app-icon-192.png"),
        "harbour" => include_bytes!("../../../assets/brand/harbour/app-icon-192.png"),
        "indigo" => include_bytes!("../../../assets/brand/indigo/app-icon-192.png"),
        "ink" => include_bytes!("../../../assets/brand/ink/app-icon-192.png"),
        "light" => include_bytes!("../../../assets/brand/light/app-icon-192.png"),
        "moss" => include_bytes!("../../../assets/brand/moss/app-icon-192.png"),
        "porcelain" => include_bytes!("../../../assets/brand/porcelain/app-icon-192.png"),
        "sage" => include_bytes!("../../../assets/brand/sage/app-icon-192.png"),
        "sand" => include_bytes!("../../../assets/brand/sand/app-icon-192.png"),
        "stone" => include_bytes!("../../../assets/brand/stone/app-icon-192.png"),
        _ => include_bytes!("../../../assets/brand/fileflop-night/app-icon-192.png"),
    }
}

/// The theme whose tile goes with a theme setting: itself, or for "auto" (and anything unknown) the one
/// `Pal::named` draws then.
pub fn theme_of(shown: &str, system_dark: bool) -> &str {
    if shown == crate::theme::OWN_NIGHT || shown == crate::theme::OWN_DAY || crate::theme::theme_def(shown).is_some() {
        shown
    } else if system_dark {
        crate::theme::AUTO_DARK
    } else {
        crate::theme::AUTO_LIGHT
    }
}

/// The tile of a theme as a picture to draw.
pub fn texture(ctx: &egui::Context, theme: &str) -> egui::TextureHandle {
    let image = match image::load_from_memory_with_format(png(theme), image::ImageFormat::Png) {
        Ok(img) => {
            let img = img.to_rgba8();
            egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw())
        }
        // (Can't happen with the pictures built in; a see-through square rather than a stop.)
        Err(_) => egui::ColorImage::new([1, 1], vec![egui::Color32::TRANSPARENT]),
    };
    ctx.load_texture("logo", image, egui::TextureOptions::LINEAR)
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_theme_has_its_own_tile() {
        let night = super::png("fileflop-night");
        for t in crate::themes::THEMES.iter().map(|t| t.id).chain(["fileflop-day"]) {
            let p = super::png(t);
            assert!(p.as_ptr() != night.as_ptr(), "{t} has no tile of its own");
            assert!(image::load_from_memory_with_format(p, image::ImageFormat::Png).is_ok(), "{t}");
        }
        assert_eq!(super::theme_of("auto", true), crate::theme::AUTO_DARK);
        assert_eq!(super::theme_of("moss", true), "moss");
    }
}
