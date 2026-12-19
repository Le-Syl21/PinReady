//! The UI fonts: one Noto setup for every page, every locale and every glyph
//! the UI draws.
//!
//! The fallback chain is noto-fonts-dl's (Noto Sans first, then the scripts
//! of our locales, then the symbols and emoji, egui's own fonts last), with
//! one choice of ours: Noto Sans Symbols 2 comes *before* Noto Color Emoji.
//! egui takes a character from the first face that has it, and the status
//! marks we draw in a color of our own (a red ⚠, a green ✔, a gold ★) exist
//! in both fonts. From the symbol font they take the label's color; from the
//! emoji font they would be the emoji's fixed yellow and green. Pictographs
//! that only the emoji font has (🔎 🌐 📁 🌙 …) still come out in color.
//!
//! The symbol font also has a few pictographs (🔍 📋 🗒 …), which then come
//! out monochrome: the UI uses look-alikes only the emoji font has (🔎 📑);
//! `pictographs_come_in_color` below keeps it that way. The one pictograph
//! drawn in a text color on purpose is the 🛈 help marker (a plain ℹ is a
//! bare "i" in Noto Sans).

/// Install the fonts in `ctx`.
pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(definitions());
}

/// The font definitions [`install`] hands to egui.
pub fn definitions() -> egui::FontDefinitions {
    noto_fonts_dl::egui::FontSetup::new()
        .emoji_first(false)
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::path::Path;

    /// Every non-ASCII character of the sources and the locale files
    /// (comments included: harmless, and simpler than parsing Rust).
    fn ui_chars() -> String {
        fn walk(dir: &Path, out: &mut BTreeSet<char>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, out);
                } else if path.ends_with("src/fonts.rs") {
                    // This file names the glyphs the UI must not use.
                } else if matches!(
                    path.extension().and_then(|e| e.to_str()),
                    Some("rs" | "toml")
                ) {
                    let text = std::fs::read_to_string(&path).unwrap();
                    out.extend(text.chars().filter(|c| !c.is_ascii()));
                }
            }
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut chars = BTreeSet::new();
        walk(&root.join("src"), &mut chars);
        walk(&root.join("locales"), &mut chars);
        chars.into_iter().collect()
    }

    /// A missing font fails here rather than as boxes ("tofu") on screen.
    #[test]
    fn every_ui_character_has_a_font() {
        let text = ui_chars();
        assert!(text.contains('🔎') && text.contains('한'));
        if let Err(missing) = noto_fonts_dl::egui::check_definitions(&definitions(), &text) {
            panic!("no font for {missing:?}");
        }
    }

    /// No pictograph of the UI is drawn by a face ahead of the color emoji
    /// (it would come out monochrome, in the text color).
    #[test]
    fn pictographs_come_in_color() {
        let mut ahead = definitions();
        for chain in ahead.families.values_mut() {
            let emoji = chain.iter().position(|n| n == "zsye").unwrap();
            chain.truncate(emoji);
        }
        let monochrome: Vec<char> = ui_chars()
            .chars()
            .filter(|c| ('\u{1F000}'..='\u{1FAFF}').contains(c) && *c != '🛈')
            .filter(|c| noto_fonts_dl::egui::check_definitions(&ahead, &c.to_string()).is_ok())
            .collect();
        assert!(
            monochrome.is_empty(),
            "monochrome pictographs: {monochrome:?}"
        );
    }

    /// The tinted status marks come from the symbol font, not the emoji
    /// font, so that they keep the label's color.
    #[test]
    fn status_marks_come_from_the_symbol_font() {
        let defs = definitions();
        let chain = &defs.families[&egui::FontFamily::Proportional];
        let pos = |name: &str| chain.iter().position(|n| n == name).unwrap();
        assert!(pos("zsym2") < pos("zsye"));
    }
}
