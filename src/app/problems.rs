//! The list the player picks a problem from, for the selected table.
//!
//! Made for whoever plays, children included: one sentence per problem, no
//! typing. It opens with the header button (Alt + its letter), the coin
//! button of a cabinet, or a click on the mark of a table that already has a
//! report. The flippers move, Start chooses, Exit closes, or the mouse does
//! it all. Choosing a problem already reported withdraws it.

use super::*;
use crate::problem_report::{self, Problem};

/// The color of a reported problem: on the tiles and under the 3D layouts.
pub(super) const PROBLEM_COLOR: egui::Color32 = egui::Color32::from_rgb(232, 72, 48);

/// One line of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Line {
    Report(Problem),
    /// "Everything works now": withdraws every report of the table.
    Fixed,
    Close,
}

/// The lines for a table with (`reported`) or without reports.
fn lines(reported: bool) -> Vec<Line> {
    let mut out: Vec<Line> = Problem::ALL.into_iter().map(Line::Report).collect();
    if reported {
        out.push(Line::Fixed);
    }
    out.push(Line::Close);
    out
}

/// The open list: which table it is about, and the line under the highlight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ProblemDialog {
    /// By path, not index: a scan may finish while the list is open.
    table: std::path::PathBuf,
    cursor: usize,
}

impl ProblemDialog {
    fn step(&mut self, count: usize, down: bool) {
        self.cursor = if down {
            (self.cursor + 1) % count
        } else {
            (self.cursor + count - 1) % count
        };
    }
}

impl App {
    /// Open the list for the selected table.
    pub(super) fn open_problem_dialog(&mut self) {
        if let Some(t) = self.tables.get(self.selected_table) {
            self.vkbd = None;
            self.problem_dialog = Some(ProblemDialog {
                table: t.path.clone(),
                cursor: 0,
            });
        }
    }

    fn problem_table(&self) -> Option<usize> {
        let d = self.problem_dialog.as_ref()?;
        self.tables.iter().position(|t| t.path == d.table)
    }

    /// A button or key while the list is open. True when the highlight moved
    /// (a held button repeats).
    pub(super) fn problem_dialog_action(&mut self, action: launcher_input::LauncherAction) -> bool {
        use launcher_input::LauncherAction as A;
        let Some(idx) = self.problem_table() else {
            self.problem_dialog = None;
            return false;
        };
        let lines = lines(!self.tables[idx].user.problems.is_empty());
        let Some(d) = self.problem_dialog.as_mut() else {
            return false;
        };
        match action {
            A::PrevCard | A::PrevRow | A::AdjustRating(..=-1) => d.step(lines.len(), false),
            A::NextCard | A::NextRow | A::AdjustRating(1..) => d.step(lines.len(), true),
            A::Launch => {
                let line = lines.get(d.cursor).copied();
                self.choose_problem_line(idx, line);
                return false;
            }
            A::Cancel | A::ReportProblem => {
                self.problem_dialog = None;
                return false;
            }
            _ => return false,
        }
        true
    }

    fn choose_problem_line(&mut self, idx: usize, line: Option<Line>) {
        self.problem_dialog = None;
        match line {
            Some(Line::Report(p)) => self.toggle_problem(idx, p),
            Some(Line::Fixed) => {
                let rel = self.rel_path_of(idx);
                self.tables[idx].user.problems.clear();
                if let Err(e) = self.db.clear_problems(&rel) {
                    log::error!("could not clear the problems of {rel}: {e}");
                }
                problem_report::update_files(None, String::new(), None);
            }
            Some(Line::Close) | None => {}
        }
    }

    /// Report the problem, or withdraw it when it was already reported.
    fn toggle_problem(&mut self, idx: usize, p: Problem) {
        let rel = self.rel_path_of(idx);
        let problems = &mut self.tables[idx].user.problems;
        if let Some(at) = problems.iter().position(|q| *q == p) {
            problems.remove(at);
            if let Err(e) = self.db.remove_problem(&rel, p.key()) {
                log::error!("could not remove the problem of {rel}: {e}");
            }
            problem_report::update_files(None, String::new(), None);
            return;
        }
        problems.push(p);
        let now = launcher::unix_now();
        log::info!("problem reported: {} for {rel}", p.key());
        if let Err(e) = self.db.add_problem(&rel, p.key(), now) {
            log::error!("could not store the problem of {rel}: {e}");
        }
        problem_report::update_files(
            Some((self.tables[idx].path.clone(), rel, p, now)),
            self.vpx_installed_tag.clone(),
            launcher::RunLog::dir(),
        );
    }

    /// Draw the list when it is open. `h` is the header's text size.
    pub(super) fn render_problem_dialog(&mut self, ctx: &egui::Context, h: f32) {
        let Some(idx) = self.problem_table() else {
            self.problem_dialog = None;
            return;
        };
        let Some(cursor) = self.problem_dialog.as_ref().map(|d| d.cursor) else {
            return;
        };
        // Enter belongs to the list, not to a field or button behind it.
        ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
        let p = theme::pal(ctx);
        let table = &self.tables[idx];
        let reported = &table.user.problems;
        let lines = lines(!reported.is_empty());
        let size = h.max(14.0);
        let row_h = size * 2.1;
        let mut clicked = None;
        let frame = egui::Frame::new()
            .fill(p.bar)
            .stroke(egui::Stroke::new(1.0, p.border))
            .corner_radius(theme::RADIUS)
            .inner_margin(size);
        let modal = egui::Modal::new(egui::Id::unique("problem-modal")).frame(frame);
        let modal = modal.show(ctx, |ui| {
            let room = ui.ctx().content_rect().width() - 4.0 * size;
            let width = (size * 28.0).min(room);
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = size * 0.25;
            ui.label(
                egui::RichText::new(t!("problem_title"))
                    .size(size * 1.2)
                    .strong(),
            );
            ui.label(
                egui::RichText::new(&table.name)
                    .size(size)
                    .color(p.accent_text),
            );
            if table.update_available {
                ui.label(
                    egui::RichText::new(format!("↑ {}", t!("problem_update")))
                        .size(size * 0.8)
                        .color(p.info),
                );
            }
            ui.add_space(size * 0.4);
            for (i, line) in lines.iter().enumerate() {
                let (rect, resp) =
                    ui.allocate_exact_size(egui::vec2(width, row_h), egui::Sense::click());
                if resp.clicked() {
                    clicked = Some(*line);
                }
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let (fill, ink) = if i == cursor {
                    (p.accent, p.on_accent)
                } else if resp.hovered() {
                    (p.raised, p.text)
                } else {
                    (p.surface, p.text)
                };
                let (text, marked) = match line {
                    Line::Report(q) => (t!(q.label_key()), reported.contains(q)),
                    Line::Fixed => (t!("problem_fixed"), false),
                    Line::Close => (t!("launcher_close"), false),
                };
                let painter = ui.painter();
                painter.rect_filled(rect, theme::RADIUS_SMALL, fill);
                let pad = size * 0.8;
                let mark = size * 1.4;
                fit_text(
                    painter,
                    egui::Rect::from_min_max(
                        rect.min + egui::vec2(pad, 0.0),
                        rect.max - egui::vec2(pad + mark, 0.0),
                    ),
                    &text,
                    size,
                    ink,
                );
                if marked {
                    paint_mark(
                        painter,
                        egui::pos2(rect.right() - pad - mark / 2.0, rect.center().y),
                        size * 0.65,
                    );
                }
            }
            ui.add_space(size * 0.3);
            let small = |text: String| {
                egui::Label::new(
                    egui::RichText::new(text)
                        .size((size * 0.7).max(11.0))
                        .color(p.text_muted),
                )
                .wrap()
            };
            ui.add(small(t!("problem_help").to_string()));
            if let Some(dir) = problem_report::dir() {
                ui.add(small(
                    t!("problem_saved_in", path = dir.display().to_string()).to_string(),
                ));
            }
        });
        if clicked.is_some() {
            self.choose_problem_line(idx, clicked);
        } else if modal.backdrop_response.clicked() {
            self.problem_dialog = None;
        }
    }
}

/// `text` on one line in `rect`, set smaller when it is too long for it.
fn fit_text(
    painter: &egui::Painter,
    rect: egui::Rect,
    text: &str,
    size: f32,
    color: egui::Color32,
) {
    let width = painter
        .layout_no_wrap(text.to_string(), egui::FontId::proportional(size), color)
        .size()
        .x;
    let size = if width > rect.width() && width > 0.0 {
        (size * rect.width() / width).max(8.0)
    } else {
        size
    };
    painter.text(
        rect.left_center(),
        egui::Align2::LEFT_CENTER,
        text,
        egui::FontId::proportional(size),
        color,
    );
}

/// The mark of a table with a reported problem: a "!" on a red disk.
pub(super) fn paint_mark(painter: &egui::Painter, center: egui::Pos2, radius: f32) {
    painter.circle_filled(center, radius, PROBLEM_COLOR);
    painter.circle_stroke(
        center,
        radius,
        egui::Stroke::new(1.5, egui::Color32::from_rgb(110, 24, 12)),
    );
    painter.text(
        center,
        egui::Align2::CENTER_CENTER,
        "!",
        egui::FontId::proportional(radius * 1.5),
        egui::Color32::WHITE,
    );
}

/// The mark and the first problem of a table, in `rect` (the name strip of
/// the 3D layouts).
pub(super) fn paint_caption_problem(
    painter: &egui::Painter,
    rect: egui::Rect,
    problems: &[Problem],
    size: f32,
    color: egui::Color32,
) {
    let Some(first) = problems.first() else {
        return;
    };
    let r = size * 0.6;
    paint_mark(painter, rect.left_center() + egui::vec2(r, 0.0), r);
    let text = match problems.len() {
        1 => t!(first.label_key()).to_string(),
        n => format!("{} (+{})", t!(first.label_key()), n - 1),
    };
    let text_rect = egui::Rect::from_min_max(rect.min + egui::vec2(r * 2.8, 0.0), rect.max);
    // On a tall, narrow playfield the words would be too small to read: the
    // mark alone says to open the list.
    let width = painter
        .layout_no_wrap(text.clone(), egui::FontId::proportional(size), color)
        .size()
        .x;
    if text_rect.width() >= width * 0.7 {
        fit_text(painter, text_rect, &text, size, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_works_now_line_needs_a_report() {
        assert_eq!(lines(false).len(), Problem::ALL.len() + 1);
        assert!(!lines(false).contains(&Line::Fixed));
        assert_eq!(lines(true)[Problem::ALL.len()], Line::Fixed);
        assert_eq!(lines(true).last(), Some(&Line::Close));
    }

    #[test]
    fn two_buttons_reach_every_line() {
        let mut d = ProblemDialog {
            table: "a.vpx".into(),
            cursor: 0,
        };
        d.step(3, false);
        assert_eq!(d.cursor, 2);
        d.step(3, true);
        assert_eq!(d.cursor, 0);
        d.step(3, true);
        assert_eq!(d.cursor, 1);
    }

    #[test]
    fn every_problem_has_a_sentence_in_every_language() {
        for lang in rust_i18n::available_locales!() {
            for p in Problem::ALL {
                let text = t!(p.label_key(), locale = lang);
                assert!(!text.contains("problem_"), "{lang}: {}", p.label_key());
            }
        }
    }
}
