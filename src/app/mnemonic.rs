//! Keyboard mnemonics, for cabinets without a mouse: a button shows one
//! underlined letter and Alt + that letter presses it.
//!
//! Alt + letter is the usual mnemonic chord and no desktop takes it for itself
//! (GNOME, KDE and Windows keep Alt+Tab, Alt+F1..F10, Alt+F4, Alt+Space; macOS
//! keeps ⌘). Ctrl is avoided on purpose: Ctrl+C copies, and the cabinet's magna
//! buttons are the Ctrl keys. Alt is only taken without Ctrl, because Windows
//! reports AltGr as Ctrl+Alt (AltGr+E is €), so typing is never disturbed. On
//! macOS Option + letter types a character (ç…): it is swallowed with the
//! chord so the launcher's type-anywhere search does not receive it.
//!
//! The letter comes from the translated label: the first letter not used yet
//! by another button of the same screen (accents ignored). A label without a
//! Latin letter (Cyrillic, CJK, Arabic…) gets the English label's letter in
//! brackets after it, as Windows does: "設定 (C)".

/// How long the character of an Alt chord may lag behind its key.
const PENDING_TEXT_SECS: f64 = 0.5;

/// `text` is the late character of an Alt chord still in `pending`: drop
/// that entry and tell the caller to drop the text.
fn take_pending(pending: &mut Vec<(char, f64)>, text: &str) -> bool {
    let mut chars = text.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else {
        return false;
    };
    let c = c.to_ascii_uppercase();
    match pending.iter().position(|(p, _)| *p == c) {
        Some(at) => {
            pending.remove(at);
            true
        }
        None => false,
    }
}

/// One frame's mnemonics on one screen.
#[derive(Clone, Default)]
pub struct Mnemonics {
    used: Vec<char>,
    /// Letters (A-Z) and digits pressed with Alt this frame.
    pressed: Vec<char>,
}

/// A label with its mnemonic letter, if one was free.
pub struct Mnemonic {
    pub text: String,
    /// Char index of the underlined letter in `text`.
    pub underline: Option<usize>,
    pub key: Option<char>,
}

/// The ASCII letter a character stands for (accents dropped), uppercase.
fn base_letter(c: char) -> Option<char> {
    let c = match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' => 'a',
        'ç' | 'Ç' | 'č' | 'Č' => 'c',
        'è' | 'é' | 'ê' | 'ë' | 'È' | 'É' | 'Ê' | 'Ë' | 'ě' | 'Ě' => 'e',
        'ì' | 'í' | 'î' | 'ï' | 'Ì' | 'Í' | 'Î' | 'Ï' => 'i',
        'ñ' | 'Ñ' | 'ň' | 'Ň' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' => 'o',
        'ù' | 'ú' | 'û' | 'ü' | 'Ù' | 'Ú' | 'Û' | 'Ü' | 'ů' | 'Ů' => 'u',
        'ý' | 'ÿ' | 'Ý' => 'y',
        'š' | 'Š' | 'ś' | 'Ś' => 's',
        'ž' | 'Ž' | 'ź' | 'Ź' | 'ż' | 'Ż' => 'z',
        'ř' | 'Ř' => 'r',
        'ł' | 'Ł' => 'l',
        'ğ' | 'Ğ' => 'g',
        c => c,
    };
    c.is_ascii_alphabetic().then(|| c.to_ascii_uppercase())
}

impl Mnemonics {
    /// Take this frame's Alt + letter / digit presses out of the input, before
    /// the launcher navigation and the search read it.
    pub fn begin(ctx: &egui::Context) -> Self {
        let mut pressed = Vec::new();
        // Letters taken as Alt chords whose typed character is still due. On
        // Wayland the text of a key comes through the input method, which can
        // hand it over in a later frame than the key itself (and after Alt was
        // released), so the frame's Alt state alone let "l" of Alt+L reach the
        // type-anywhere search.
        let pending_id = egui::Id::unique("pinready_mnemonic_pending_text");
        let mut pending: Vec<(char, f64)> =
            ctx.data(|d| d.get_temp(pending_id)).unwrap_or_default();
        ctx.input_mut(|i| {
            let now = i.time;
            pending.retain(|(_, t)| now - t < PENDING_TEXT_SECS);
            let chord = |m: &egui::Modifiers| m.alt && !m.ctrl && !m.mac_cmd;
            let alt_held = chord(&i.modifiers);
            i.events.retain(|e| match e {
                egui::Event::Key {
                    key,
                    pressed: down,
                    modifiers,
                    ..
                } if chord(modifiers) => {
                    let name = key.name();
                    let c = name.chars().next().filter(|_| name.chars().count() == 1);
                    match c.filter(|c| c.is_ascii_alphanumeric()) {
                        Some(c) => {
                            if *down {
                                pressed.push(c.to_ascii_uppercase());
                                pending.push((c.to_ascii_uppercase(), now));
                            }
                            false
                        }
                        None => true,
                    }
                }
                // what Option + letter typed on macOS
                egui::Event::Text(s) if alt_held => {
                    take_pending(&mut pending, s);
                    false
                }
                egui::Event::Text(s) => !take_pending(&mut pending, s),
                _ => true,
            });
        });
        ctx.data_mut(|d| d.insert_temp(pending_id, pending));
        Self {
            used: Vec::new(),
            pressed,
        }
    }

    /// Give `text` the first free letter; `english` supplies one when `text`
    /// has no Latin letter.
    pub fn pick(&mut self, text: &str, english: &str) -> Mnemonic {
        for (idx, c) in text.chars().enumerate() {
            if let Some(b) = base_letter(c)
                && !self.used.contains(&b)
            {
                self.used.push(b);
                return Mnemonic {
                    text: text.to_string(),
                    underline: Some(idx),
                    key: Some(b),
                };
            }
        }
        let has_latin = text.chars().any(|c| base_letter(c).is_some());
        if !has_latin
            && let Some(b) = english
                .chars()
                .filter_map(base_letter)
                .find(|b| !self.used.contains(b))
        {
            self.used.push(b);
            let text = format!("{text} ({b})");
            let idx = text.chars().count() - 2;
            return Mnemonic {
                text,
                underline: Some(idx),
                key: Some(b),
            };
        }
        Mnemonic {
            text: text.to_string(),
            underline: None,
            key: None,
        }
    }

    /// Alt + this mnemonic's letter was pressed this frame.
    pub fn hit(&self, m: &Mnemonic) -> bool {
        m.key.is_some_and(|k| self.pressed.contains(&k))
    }

    /// Alt + this digit was pressed this frame.
    pub fn digit(&self, d: u32) -> bool {
        char::from_digit(d, 10).is_some_and(|c| self.pressed.contains(&c))
    }
}

/// Where the screen's mnemonics are kept for the pages drawn inside it (see
/// [`Mnemonics::share`]), so a page's buttons get letters without the
/// `Mnemonics` being passed down through every page function.
fn shared_id() -> egui::Id {
    egui::Id::unique("pinready_shared_mnemonics")
}

impl Mnemonics {
    /// Hand what is left of this frame's letters to the page drawn next:
    /// [`button`] picks from them.
    pub fn share(self, ctx: &egui::Context) {
        ctx.data_mut(|d| d.insert_temp(shared_id(), self));
    }

    /// Stop sharing (the page is drawn).
    pub fn unshare(ctx: &egui::Context) {
        ctx.data_mut(|d| d.remove::<Mnemonics>(shared_id()));
    }
}

/// A button with an Alt letter, for the pages of the configuration: true
/// when it is clicked or its Alt + letter is pressed. `english` gives a
/// letter to a label with no Latin one; `hint` is its tooltip (the Alt
/// shortcut is added to it); `primary` draws it as the page's main action.
/// Without a shared [`Mnemonics`] (see [`Mnemonics::share`]) it has no letter.
pub fn button(
    ui: &mut egui::Ui,
    text: &str,
    english: &str,
    hint: &str,
    enabled: bool,
    primary: bool,
) -> bool {
    let ctx = ui.ctx().clone();
    let shared: Option<Mnemonics> = ctx.data_mut(|d| d.get_temp(shared_id()));
    let (m, hit) = match shared {
        Some(mut mn) => {
            let m = mn.pick(text, english);
            let hit = enabled && mn.hit(&m);
            ctx.data_mut(|d| d.insert_temp(shared_id(), mn));
            (m, hit)
        }
        None => (
            Mnemonic {
                text: text.to_string(),
                underline: None,
                key: None,
            },
            false,
        ),
    };
    let p = super::theme::pal(&ctx);
    let widget = if primary {
        let text = m.widget_text(ui, super::theme::primary_fg(&p, enabled), None);
        super::theme::primary_button_text(text, &p, enabled)
    } else {
        egui::Button::new(m.widget_text(ui, ui.visuals().text_color(), None))
    };
    let mut r = ui.add_enabled(enabled, widget);
    let tip = match (hint.is_empty(), m.hint()) {
        (false, Some(alt)) => format!("{hint} ({alt})"),
        (false, None) => hint.to_string(),
        (true, Some(alt)) => alt,
        (true, None) => String::new(),
    };
    if !tip.is_empty() {
        r = r.on_hover_text(tip);
    }
    r.clicked() || hit
}

/// Whether the keyboard is in use (a key pressed since the pointer last
/// moved): then the widget with the keyboard focus gets a ring that can be
/// seen from a distance. egui only shows the focus with its "pressed" look,
/// too faint on a cabinet playfield.
pub fn paint_focus_ring(ctx: &egui::Context, color: egui::Color32) {
    let id = egui::Id::unique("pinready_keyboard_in_use");
    let (keyed, pointed) = ctx.input(|i| {
        (
            i.events
                .iter()
                .any(|e| matches!(e, egui::Event::Key { pressed: true, .. })),
            i.pointer.delta() != egui::Vec2::ZERO || i.pointer.any_pressed(),
        )
    });
    let mut in_use = ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    if keyed {
        in_use = true;
    } else if pointed {
        in_use = false;
    }
    ctx.data_mut(|d| d.insert_temp(id, in_use));
    if !in_use {
        return;
    }
    let Some(focused) = ctx.memory(|m| m.focused()) else {
        return;
    };
    let Some(r) = ctx.read_response(focused) else {
        return;
    };
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("pinready_focus_ring"),
    ));
    painter.rect_stroke(
        r.rect.expand(3.0),
        5.0,
        egui::Stroke::new(3.0, color),
        egui::StrokeKind::Outside,
    );
}

impl Mnemonic {
    /// The label as button text, its letter underlined.
    pub fn widget_text(
        &self,
        ui: &egui::Ui,
        color: egui::Color32,
        size: Option<f32>,
    ) -> egui::WidgetText {
        let mut font = egui::TextStyle::Button.resolve(ui.style());
        if let Some(s) = size {
            font.size = s;
        }
        let mut job = egui::text::LayoutJob::default();
        let plain = egui::TextFormat {
            font_id: font.clone(),
            color,
            ..Default::default()
        };
        let mut underlined = plain.clone();
        underlined.underline = egui::Stroke::new((font.size / 14.0).max(1.0), color);
        for (i, c) in self.text.chars().enumerate() {
            let fmt = if Some(i) == self.underline {
                underlined.clone()
            } else {
                plain.clone()
            };
            job.append(&c.to_string(), 0.0, fmt);
        }
        job.into()
    }

    /// "Alt+C", for a tooltip.
    pub fn hint(&self) -> Option<String> {
        self.key.map(|k| format!("Alt+{k}"))
    }

    /// The button's response with its "Alt+C" tooltip.
    pub fn tooltip(&self, r: egui::Response) -> egui::Response {
        match self.hint() {
            Some(h) => r.on_hover_text(h),
            None => r,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picker() -> Mnemonics {
        Mnemonics {
            used: Vec::new(),
            pressed: Vec::new(),
        }
    }

    #[test]
    fn first_free_letter_accents_ignored() {
        let mut m = picker();
        let a = m.pick("Configuration", "Configuration");
        assert_eq!((a.key, a.underline), (Some('C'), Some(0)));
        let b = m.pick("Écran", "Screen");
        // É stands for E, still free
        assert_eq!((b.key, b.underline), (Some('E'), Some(0)));
        let c = m.pick("Quitter", "Quit");
        assert_eq!(c.key, Some('Q'));
        let d = m.pick("Continuer", "Continue");
        // C taken: the next free letter of the label
        assert_eq!((d.key, d.underline), (Some('O'), Some(1)));
    }

    #[test]
    fn label_without_latin_letter_borrows_the_english_one() {
        let mut m = picker();
        let a = m.pick("設定", "Configuration");
        assert_eq!(a.text, "設定 (C)");
        assert_eq!(a.key, Some('C'));
        assert_eq!(a.text.chars().nth(a.underline.unwrap()), Some('C'));
    }

    #[test]
    fn arrows_and_symbols_are_skipped() {
        let mut m = picker();
        let a = m.pick("\u{2190}  Précédent", "Previous");
        assert_eq!((a.key, a.underline), (Some('P'), Some(3)));
    }

    fn frame(
        ctx: &egui::Context,
        t: f64,
        modifiers: egui::Modifiers,
        events: Vec<egui::Event>,
    ) -> (Mnemonics, Vec<egui::Event>) {
        let mut seen = Vec::new();
        let mut mn = None;
        let input = egui::RawInput {
            time: Some(t),
            events: std::iter::once(egui::Event::ModifiersChanged(modifiers))
                .chain(events)
                .collect(),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            mn = Some(Mnemonics::begin(ui.ctx()));
            seen = ui.input(|i| {
                i.events
                    .iter()
                    .filter(|e| !matches!(e, egui::Event::ModifiersChanged(_)))
                    .cloned()
                    .collect()
            });
        });
        out.textures_delta.clear();
        (mn.unwrap(), seen)
    }

    fn key_l(modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key: egui::Key::L,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn late_text_of_an_alt_chord_is_dropped() {
        let ctx = egui::Context::default();
        let (mn, seen) = frame(
            &ctx,
            1.0,
            egui::Modifiers::ALT,
            vec![key_l(egui::Modifiers::ALT)],
        );
        assert_eq!(mn.pressed, vec!['L']);
        assert!(seen.is_empty());
        // the input method hands "l" over a frame later, Alt already released
        let (_, seen) = frame(
            &ctx,
            1.05,
            egui::Modifiers::NONE,
            vec![egui::Event::Text("l".into())],
        );
        assert!(seen.is_empty(), "{seen:?}");
        // the next "l" is typed for real
        let (_, seen) = frame(
            &ctx,
            1.1,
            egui::Modifiers::NONE,
            vec![egui::Event::Text("l".into())],
        );
        assert_eq!(seen, vec![egui::Event::Text("l".into())]);
    }

    #[test]
    fn text_in_the_same_frame_clears_the_pending_letter() {
        let ctx = egui::Context::default();
        let (_, seen) = frame(
            &ctx,
            1.0,
            egui::Modifiers::ALT,
            vec![key_l(egui::Modifiers::ALT), egui::Event::Text("l".into())],
        );
        assert!(seen.is_empty());
        let (_, seen) = frame(
            &ctx,
            1.05,
            egui::Modifiers::NONE,
            vec![egui::Event::Text("l".into())],
        );
        assert_eq!(seen, vec![egui::Event::Text("l".into())]);
    }
}
