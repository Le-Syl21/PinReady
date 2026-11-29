//! The on-screen keyboard of the launcher's search.
//!
//! A cabinet often has no keyboard, and the search is type-anywhere: without
//! one it could not be used. This keyboard types into the same search, with
//! the mouse or a touch screen, or with the cabinet's buttons: while it is
//! open the flippers move left and right (on to the next or previous row at
//! the end of one, so the two flippers alone reach every key), the upper
//! flippers move up and down (the MagnaSave buttons too), Start (or Enter)
//! presses the key under the highlight and Exit (or Escape) closes it.
//!
//! It opens with the header button (Alt + its letter), the small keyboard
//! chip always shown in a corner of the launcher, the cabinet's Lockbar
//! button, or on a cabinet a short tap on Left Alt (the key keyboard
//! encoders send for the Lockbar button).

use rust_i18n::t;
use std::time::{Duration, Instant};

/// One key of the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Space,
    Backspace,
    Clear,
    Close,
}

impl Key {
    /// Width in key units.
    fn width(self) -> usize {
        match self {
            Key::Space => 4,
            Key::Char(_) => 1,
            _ => 2,
        }
    }
}

const fn row(chars: [char; 10]) -> [Key; 10] {
    let mut keys = [Key::Space; 10];
    let mut i = 0;
    while i < 10 {
        keys[i] = Key::Char(chars[i]);
        i += 1;
    }
    keys
}

const DIGITS: [Key; 10] = row(['1', '2', '3', '4', '5', '6', '7', '8', '9', '0']);
const ROW_A: [Key; 10] = row(['A', 'B', 'C', 'D', 'E', 'F', 'G', 'H', 'I', 'J']);
const ROW_K: [Key; 10] = row(['K', 'L', 'M', 'N', 'O', 'P', 'Q', 'R', 'S', 'T']);
const ROW_U: [Key; 10] = row(['U', 'V', 'W', 'X', 'Y', 'Z', '\'', '-', '&', '.']);
const ROW_EDIT: [Key; 4] = [Key::Space, Key::Backspace, Key::Clear, Key::Close];

/// The rows, top to bottom. Letters in alphabetical order: easier to find
/// with buttons than a typewriter layout, and the same in every language.
pub const ROWS: [&[Key]; 5] = [&DIGITS, &ROW_A, &ROW_K, &ROW_U, &ROW_EDIT];

/// Every row is this many key units wide.
pub const UNITS: usize = 10;

/// What a key press did to the search.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The search text changed.
    Edited,
    /// Nothing to do (backspace on an empty search).
    Nothing,
    /// The keyboard is to be closed.
    Close,
}

/// The keyboard's state: the key under the highlight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VirtualKeyboard {
    pub row: usize,
    pub col: usize,
}

/// Where the key `col` of row `row` starts, in key units.
pub fn key_start(row: usize, col: usize) -> usize {
    ROWS[row][..col].iter().map(|k| k.width()).sum()
}

/// The key of row `row` that covers the key unit `unit`.
fn key_at(row: usize, unit: usize) -> usize {
    let mut start = 0;
    for (i, k) in ROWS[row].iter().enumerate() {
        start += k.width();
        if unit < start {
            return i;
        }
    }
    ROWS[row].len() - 1
}

impl VirtualKeyboard {
    /// Opened on the first letter.
    pub fn new() -> Self {
        VirtualKeyboard { row: 1, col: 0 }
    }

    pub fn key(&self) -> Key {
        ROWS[self.row][self.col]
    }

    /// One key to the left; from the first key of a row, the last key of
    /// the row above (the bottom row from the top one). A cabinet with only
    /// the two flippers still reaches every key.
    pub fn left(&mut self) {
        if self.col > 0 {
            self.col -= 1;
        } else {
            self.row = (self.row + ROWS.len() - 1) % ROWS.len();
            self.col = ROWS[self.row].len() - 1;
        }
    }

    /// One key to the right; from the last key of a row, the first key of
    /// the row below (the top row from the bottom one).
    pub fn right(&mut self) {
        if self.col + 1 < ROWS[self.row].len() {
            self.col += 1;
        } else {
            self.row = (self.row + 1) % ROWS.len();
            self.col = 0;
        }
    }

    /// One row up (wrapping to the bottom), on the key above the middle of
    /// this one.
    pub fn up(&mut self) {
        let row = (self.row + ROWS.len() - 1) % ROWS.len();
        self.move_to_row(row);
    }

    /// One row down (wrapping to the top).
    pub fn down(&mut self) {
        let row = (self.row + 1) % ROWS.len();
        self.move_to_row(row);
    }

    fn move_to_row(&mut self, row: usize) {
        let middle = key_start(self.row, self.col) + (self.key().width() - 1) / 2;
        self.row = row;
        self.col = key_at(row, middle);
    }
}

/// Apply `key` to the search text `filter`. Letters are typed in lowercase,
/// the search ignores case anyway.
pub fn press(key: Key, filter: &mut String) -> Outcome {
    match key {
        Key::Char(c) => {
            filter.push(c.to_ascii_lowercase());
            Outcome::Edited
        }
        Key::Space => {
            filter.push(' ');
            Outcome::Edited
        }
        Key::Backspace => {
            if filter.pop().is_some() {
                Outcome::Edited
            } else {
                Outcome::Nothing
            }
        }
        Key::Clear => {
            if filter.is_empty() {
                Outcome::Nothing
            } else {
                filter.clear();
                Outcome::Edited
            }
        }
        Key::Close => Outcome::Close,
    }
}

/// A short tap on Left Alt alone (pressed and released quickly, with no
/// other key or click in between). Keyboard encoders send Left Alt for the
/// Lockbar button; a longer press is Alt held to read the header's letters.
#[derive(Debug, Default)]
pub struct AltTap {
    pressed_at: Option<Instant>,
}

/// Longest press that still counts as a tap.
const TAP_MAX: Duration = Duration::from_millis(400);

impl AltTap {
    /// Look at this frame's events; true when they end a tap.
    pub fn feed(&mut self, events: &[egui::Event], now: Instant) -> bool {
        let mut tapped = false;
        for e in events {
            match e {
                egui::Event::Key {
                    key: egui::Key::AltLeft,
                    pressed,
                    repeat,
                    ..
                } => {
                    if *pressed {
                        if !repeat {
                            self.pressed_at = Some(now);
                        }
                    } else {
                        tapped = self
                            .pressed_at
                            .take()
                            .is_some_and(|at| now.duration_since(at) <= TAP_MAX);
                    }
                }
                egui::Event::Key { pressed: true, .. }
                | egui::Event::PointerButton { pressed: true, .. } => {
                    self.pressed_at = None;
                }
                _ => {}
            }
        }
        tapped
    }
}

/// A keyboard drawn with lines, in `rect` (no font has a keyboard glyph
/// for sure): its outline, three rows of keys, a space bar.
pub fn paint_icon(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let h = rect.height().min(rect.width() / 1.6);
    let body = egui::Rect::from_center_size(rect.center(), egui::vec2(h * 1.6, h));
    let stroke = egui::Stroke::new((h / 12.0).max(1.0), color);
    painter.rect_stroke(body, h * 0.15, stroke, egui::StrokeKind::Inside);
    let key = h * 0.13;
    let gap_x = body.width() / 6.0;
    for (r, count) in [(0.3, 5), (0.5, 4)] {
        let y = body.top() + body.height() * r;
        let x0 = body.center().x - (count - 1) as f32 * gap_x / 2.0;
        for k in 0..count {
            painter.rect_filled(
                egui::Rect::from_center_size(
                    egui::pos2(x0 + k as f32 * gap_x, y),
                    egui::vec2(key, key),
                ),
                0.0,
                color,
            );
        }
    }
    let y = body.top() + body.height() * 0.74;
    painter.line_segment(
        [
            egui::pos2(body.left() + body.width() * 0.3, y),
            egui::pos2(body.right() - body.width() * 0.3, y),
        ],
        stroke,
    );
}

impl super::App {
    /// Open the on-screen keyboard, or close it.
    pub(super) fn toggle_vkbd(&mut self) {
        self.vkbd = match self.vkbd {
            Some(_) => None,
            None => Some(VirtualKeyboard::new()),
        };
    }

    /// The tooltip of what opens the keyboard: what it is for, and its
    /// shortcuts.
    pub(super) fn vkbd_tooltip(&self, m: &super::mnemonic::Mnemonic) -> String {
        let keys = m.hint().unwrap_or_default();
        t!(
            "launcher_keyboard_tip",
            button = t!("input_lockbar"),
            keys = keys
        )
        .to_string()
    }

    /// The chip that opens the keyboard, always shown in the bottom-left
    /// corner of `screen` (even when the header has faded), and the keyboard
    /// itself when it is open. `h` is the header's text size.
    pub(super) fn render_vkbd(
        &mut self,
        ctx: &egui::Context,
        screen: egui::Rect,
        h: f32,
        m: &super::mnemonic::Mnemonic,
    ) {
        let p = super::theme::pal(ctx);
        let Some(kb) = self.vkbd else {
            self.render_vkbd_chip(ctx, screen, h, m, &p);
            return;
        };

        let u = (h * 2.6).max(30.0);
        let gap = (u * 0.12).round();
        let width = UNITS as f32 * u + (UNITS - 1) as f32 * gap;
        let lift = super::launcher_ui::caption_height(screen) + h;
        let mut pressed: Option<(usize, usize)> = None;
        egui::Area::new(egui::Id::unique("launcher_vkbd"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -lift])
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(p.bar)
                    .stroke(egui::Stroke::new(1.0, p.border))
                    .corner_radius(super::theme::RADIUS)
                    .inner_margin(gap * 2.0)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
                        // what is typed, or the search hint
                        let (line, _) = ui
                            .allocate_exact_size(egui::vec2(width, u * 0.9), egui::Sense::hover());
                        let painter = ui.painter();
                        painter.rect_filled(line, super::theme::RADIUS_SMALL, p.raised);
                        let font = egui::FontId::proportional(u * 0.45);
                        let (text, color) = if self.table_filter.is_empty() {
                            (
                                t!("launcher_search", count = self.tables.len()).to_string(),
                                p.text_faint,
                            )
                        } else {
                            (format!("{}|", self.table_filter), p.text)
                        };
                        painter.text(
                            line.left_center() + egui::vec2(u * 0.3, 0.0),
                            egui::Align2::LEFT_CENTER,
                            text,
                            font.clone(),
                            color,
                        );
                        for (r, keys) in ROWS.iter().enumerate() {
                            let (row_rect, _) =
                                ui.allocate_exact_size(egui::vec2(width, u), egui::Sense::hover());
                            for (c, key) in keys.iter().enumerate() {
                                let x = row_rect.left() + key_start(r, c) as f32 * (u + gap);
                                let w = key.width() as f32 * (u + gap) - gap;
                                let rect = egui::Rect::from_min_size(
                                    egui::pos2(x, row_rect.top()),
                                    egui::vec2(w, u),
                                );
                                let resp = ui.interact(
                                    rect,
                                    egui::Id::unique(("launcher_vkbd_key", r, c)),
                                    egui::Sense::click(),
                                );
                                if resp.clicked() {
                                    pressed = Some((r, c));
                                }
                                let focused = kb.row == r && kb.col == c;
                                let (fill, ink) = if focused {
                                    (p.accent, p.on_accent)
                                } else if resp.hovered() {
                                    (p.raised, p.text)
                                } else {
                                    (p.surface, p.text)
                                };
                                let painter = ui.painter();
                                painter.rect_filled(rect, super::theme::RADIUS_SMALL, fill);
                                painter.rect_stroke(
                                    rect,
                                    super::theme::RADIUS_SMALL,
                                    egui::Stroke::new(1.0, p.border),
                                    egui::StrokeKind::Inside,
                                );
                                let label = match key {
                                    Key::Char(ch) => ch.to_string(),
                                    Key::Space => t!("launcher_kbd_space").to_string(),
                                    Key::Backspace => "←".to_string(),
                                    Key::Clear => t!("launcher_kbd_clear").to_string(),
                                    Key::Close => t!("launcher_kbd_close").to_string(),
                                };
                                let size = if matches!(key, Key::Char(_) | Key::Backspace) {
                                    u * 0.5
                                } else {
                                    u * 0.34
                                };
                                // a word too long for its key gets smaller
                                let galley = painter.layout_no_wrap(
                                    label.clone(),
                                    egui::FontId::proportional(size),
                                    ink,
                                );
                                let room = w - u * 0.2;
                                let size = if galley.size().x > room {
                                    (size * room / galley.size().x).max(8.0)
                                } else {
                                    size
                                };
                                painter.text(
                                    rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    label,
                                    egui::FontId::proportional(size),
                                    ink,
                                );
                            }
                        }
                        // how to use it with the cabinet's buttons
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(t!("launcher_kbd_help"))
                                    .size((u * 0.3).max(10.0))
                                    .color(p.text_muted),
                            )
                            .wrap(),
                        );
                        ui.set_max_width(width);
                    });
            });
        if let Some((r, c)) = pressed {
            if let Some(k) = self.vkbd.as_mut() {
                k.row = r;
                k.col = c;
            }
            self.vkbd_press(ROWS[r][c]);
        }
    }

    fn render_vkbd_chip(
        &mut self,
        ctx: &egui::Context,
        screen: egui::Rect,
        h: f32,
        m: &super::mnemonic::Mnemonic,
        p: &super::theme::Palette,
    ) {
        let margin = (h * 0.6).max(6.0);
        let mut label = t!("input_lockbar").to_string();
        if let Some(keys) = m.hint() {
            label = format!("{label} · {keys}");
        }
        let font = egui::FontId::proportional((h * 0.8).max(10.0));
        let tooltip = self.vkbd_tooltip(m);
        let open = egui::Area::new(egui::Id::unique("launcher_vkbd_chip"))
            .order(egui::Order::Foreground)
            .fixed_pos(egui::pos2(screen.left() + margin, screen.bottom() - margin))
            .pivot(egui::Align2::LEFT_BOTTOM)
            .show(ctx, |ui| {
                let galley = ui.painter().layout_no_wrap(label, font, p.text_muted);
                let icon = egui::vec2(h * 1.6, h);
                let pad = egui::vec2(h * 0.5, h * 0.35);
                let size = egui::vec2(
                    pad.x * 3.0 + icon.x + galley.size().x,
                    pad.y * 2.0 + icon.y.max(galley.size().y),
                );
                let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
                let painter = ui.painter();
                let fill = if resp.hovered() {
                    p.raised
                } else {
                    egui::Color32::from_black_alpha(150)
                };
                painter.rect_filled(rect, size.y / 2.0, fill);
                painter.rect_stroke(
                    rect,
                    size.y / 2.0,
                    egui::Stroke::new(1.0, p.border),
                    egui::StrokeKind::Inside,
                );
                let icon_rect = egui::Rect::from_min_size(
                    egui::pos2(rect.left() + pad.x, rect.center().y - icon.y / 2.0),
                    icon,
                );
                paint_icon(painter, icon_rect, p.text_muted);
                painter.galley(
                    egui::pos2(
                        icon_rect.right() + pad.x,
                        rect.center().y - galley.size().y / 2.0,
                    ),
                    galley,
                    p.text_muted,
                );
                if resp.hovered() {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                resp.on_hover_text(tooltip).clicked()
            })
            .inner;
        if open {
            self.vkbd = Some(VirtualKeyboard::new());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_is_ten_units_wide() {
        for (r, keys) in ROWS.iter().enumerate() {
            let w: usize = keys.iter().map(|k| k.width()).sum();
            assert_eq!(w, UNITS, "row {r}");
        }
    }

    #[test]
    fn left_and_right_go_on_to_the_next_row() {
        let mut k = VirtualKeyboard::new();
        assert_eq!(k.key(), Key::Char('A'));
        k.left(); // end of the digits row
        assert_eq!(k.key(), Key::Char('0'));
        k.right();
        assert_eq!(k.key(), Key::Char('A'));
        let mut k = VirtualKeyboard { row: 1, col: 9 }; // J
        k.right();
        assert_eq!(k.key(), Key::Char('K'));
        // the last key of the keyboard leads back to the first one, and back
        let mut k = VirtualKeyboard { row: 4, col: 3 };
        k.right();
        assert_eq!(k.key(), Key::Char('1'));
        k.left();
        assert_eq!((k.row, k.col), (4, 3));
    }

    #[test]
    fn up_and_down_keep_the_column_and_land_on_wide_keys() {
        let mut k = VirtualKeyboard::new();
        k.right(); // B
        k.up();
        assert_eq!(k.key(), Key::Char('2'));
        k.up(); // wraps to the bottom row: B's column is under the space bar
        assert_eq!(k.key(), Key::Space);
        k.right();
        assert_eq!(k.key(), Key::Backspace);
        k.up(); // above the backspace's first unit: U V W X Y | Z ...
        assert_eq!(k.key(), Key::Char('Y'));
        let mut k = VirtualKeyboard { row: 4, col: 3 }; // Close
        k.down(); // wraps to the digits, under its middle
        assert_eq!(k.key(), Key::Char('9'));
    }

    #[test]
    fn keys_edit_the_search() {
        let mut s = String::new();
        assert_eq!(press(Key::Char('A'), &mut s), Outcome::Edited);
        assert_eq!(press(Key::Space, &mut s), Outcome::Edited);
        assert_eq!(press(Key::Char('7'), &mut s), Outcome::Edited);
        assert_eq!(s, "a 7");
        assert_eq!(press(Key::Backspace, &mut s), Outcome::Edited);
        assert_eq!(s, "a ");
        assert_eq!(press(Key::Clear, &mut s), Outcome::Edited);
        assert_eq!(press(Key::Backspace, &mut s), Outcome::Nothing);
        assert_eq!(press(Key::Clear, &mut s), Outcome::Nothing);
        assert_eq!(press(Key::Close, &mut s), Outcome::Close);
    }

    fn alt(pressed: bool) -> egui::Event {
        egui::Event::Key {
            key: egui::Key::AltLeft,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::ALT,
        }
    }

    #[test]
    fn a_short_alt_alone_is_a_tap() {
        let t0 = Instant::now();
        let mut tap = AltTap::default();
        assert!(!tap.feed(&[alt(true)], t0));
        assert!(tap.feed(&[alt(false)], t0 + Duration::from_millis(150)));
        // held to read the letters: not a tap
        assert!(!tap.feed(&[alt(true)], t0));
        assert!(!tap.feed(&[alt(false)], t0 + Duration::from_secs(1)));
        // Alt + a letter: not a tap
        let k = egui::Event::Key {
            key: egui::Key::K,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::ALT,
        };
        assert!(!tap.feed(&[alt(true), k], t0));
        assert!(!tap.feed(&[alt(false)], t0 + Duration::from_millis(100)));
    }
}
