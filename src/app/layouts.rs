//! The launcher's layouts, and the wheel bar.
//!
//! - **Grid**: the tiles (`launcher_ui.rs`).
//! - **Carousel**: the turntable (`carousel.rs`).
//! - **Wheels**: the selected table's playfield clip fills the screen (its
//!   backglass while there is no clip), with a row of wheels along the bottom,
//!   the selected one in the middle and larger, the table's name under it.
//!   The row fades out after a few idle seconds and comes back on any input,
//!   so the clip plays alone like on an attract screen.
//! - **Cover flow, stack, wave, cascade, accordion, zoom**: cards in 3D
//!   (`cardfx.rs`).
//! - **Arcade**: a row of cabinets the camera walks along (`arcade.rs`).

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LauncherLayout {
    Grid,
    Carousel,
    CoverFlow,
    Stack,
    Wave,
    Cascade,
    Accordion,
    Zoom,
    Wheels,
    Arcade,
}

impl LauncherLayout {
    pub const ALL: [Self; 10] = [
        Self::Grid,
        Self::Carousel,
        Self::CoverFlow,
        Self::Stack,
        Self::Wave,
        Self::Cascade,
        Self::Accordion,
        Self::Zoom,
        Self::Wheels,
        Self::Arcade,
    ];

    /// The value stored in `launcher_layout`.
    pub fn key(self) -> &'static str {
        match self {
            Self::Grid => "grid",
            Self::Carousel => "carousel",
            Self::CoverFlow => "coverflow",
            Self::Stack => "stack",
            Self::Wave => "wave",
            Self::Cascade => "cascade",
            Self::Accordion => "accordion",
            Self::Zoom => "zoom",
            Self::Wheels => "wheels",
            Self::Arcade => "arcade",
        }
    }

    pub fn from_key(k: Option<&str>) -> Self {
        Self::ALL
            .into_iter()
            .find(|l| Some(l.key()) == k)
            .unwrap_or(Self::Grid)
    }

    /// The next one, for the header button.
    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|&l| l == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }

    pub fn label(self) -> String {
        match self {
            Self::Grid => t!("launcher_view_grid"),
            Self::Carousel => t!("launcher_view_carousel"),
            Self::CoverFlow => t!("launcher_view_coverflow"),
            Self::Stack => t!("launcher_view_stack"),
            Self::Wave => t!("launcher_view_wave"),
            Self::Cascade => t!("launcher_view_cascade"),
            Self::Accordion => t!("launcher_view_accordion"),
            Self::Zoom => t!("launcher_view_zoom"),
            Self::Wheels => t!("launcher_view_wheels"),
            Self::Arcade => t!("launcher_view_arcade"),
        }
        .to_string()
    }

    /// The card effect this layout draws, if it is one.
    pub fn card_fx(self) -> Option<super::cardfx::CardFx> {
        use super::cardfx::CardFx;
        Some(match self {
            Self::CoverFlow => CardFx::CoverFlow,
            Self::Stack => CardFx::Stack,
            Self::Wave => CardFx::Wave,
            Self::Cascade => CardFx::Cascade,
            Self::Accordion => CardFx::Accordion,
            Self::Zoom => CardFx::Zoom,
            _ => return None,
        })
    }

    /// Whether the tiles' shape and fit settings apply (pictures in cards).
    pub fn uses_tiles(self) -> bool {
        !matches!(self, Self::Wheels | Self::Arcade)
    }

    /// Whether the selected table's clip should be decoded at screen size
    /// (it fills the screen) rather than tile size.
    pub fn full_screen_clip(self) -> bool {
        matches!(self, Self::Wheels | Self::Arcade)
    }
}

/// Wheels drawn on each side of the selected one.
const WHEEL_SIDE: i64 = 4;
/// Seconds without input before a layout's tiles and name fade out,
/// leaving the selected table's clip alone on the screen.
const IDLE_S: f32 = 6.0;
/// Fade duration (seconds).
const IDLE_FADE_S: f32 = 0.6;
/// How dark the clip behind the tiles is while they are shown (0 to 255).
pub(super) const CLIP_DIM: u8 = 110;

/// How visible the tiles are `idle` seconds after the last input: 1 shown,
/// 0 faded out.
fn idle_alpha_after(idle: f32) -> f32 {
    (1.0 - (idle - IDLE_S) / IDLE_FADE_S).clamp(0.0, 1.0)
}

/// Size (relative to the selected wheel) and horizontal place (in wheel
/// widths from the centre) of the wheel `off` tables away from the selected
/// one.
pub(super) fn wheel_slot(off: f32) -> (f32, f32) {
    let a = off.abs();
    let scale = if a < 1.0 {
        1.0 - 0.3 * a
    } else {
        0.7 - 0.07 * (a - 1.0)
    }
    .max(0.3);
    // the selected wheel needs more room than its neighbours
    let x = off.signum()
        * if a < 1.0 {
            0.88 * a
        } else {
            0.88 + 0.72 * (a - 1.0)
        };
    (scale, x)
}

/// What a tile shows: a picture (clip, wheel or table picture), the blurred
/// copy and edge colour that fill its bands, and whether it is a wheel.
pub(super) struct TileArt {
    pub tex: Option<egui::TextureHandle>,
    pub backdrop: Option<super::tile_fit::Backdrop>,
    pub wheel: bool,
}

impl App {
    /// How visible the layout's tiles and name are this frame: 1 shown, 0
    /// faded out after a few seconds without input, so the selected table's
    /// clip can be watched on its own. Any input (pointer, key, cabinet
    /// button, see [`App::wake_layout`]) or a new selection brings them back.
    /// Only for the layouts that play the clip behind the tiles.
    pub(super) fn idle_alpha(&mut self, ui: &egui::Ui) -> f32 {
        let now = std::time::Instant::now();
        let input = ui.input(|i| {
            i.pointer.delta() != egui::Vec2::ZERO
                || i.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::Key { pressed: true, .. }
                            | egui::Event::PointerButton { pressed: true, .. }
                    )
                })
        });
        if input
            || self.vkbd.is_some()
            || self.problem_dialog.is_some()
            || self.idle_last_sel != Some(self.selected_table)
        {
            self.idle_last_sel = Some(self.selected_table);
            self.idle_active_at = now;
        }
        let idle = now.duration_since(self.idle_active_at).as_secs_f32();
        let alpha = idle_alpha_after(idle);
        if alpha > 0.0 {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(if idle > IDLE_S {
                    16
                } else {
                    250
                }));
        }
        alpha
    }

    /// A cabinet button was pressed: bring the faded tiles back. (egui never
    /// sees the joystick, so [`App::idle_alpha`] cannot notice it.)
    pub(super) fn wake_layout(&mut self) {
        self.idle_active_at = std::time::Instant::now();
    }

    /// The selected table's clip plays behind the whole layout, not in its
    /// tile (a setting, for the layouts made of tiles).
    pub(super) fn clip_behind(&self) -> bool {
        self.clip_background && self.launcher_layout.uses_tiles()
    }

    /// The selected table's clip, else its picture darkened, filling `rect`;
    /// the clip is darkened by `clip_dim` (0 to 255) so what is drawn over
    /// it stays readable. False when there is nothing to show yet.
    pub(super) fn paint_selected_behind(
        &self,
        painter: &egui::Painter,
        rect: egui::Rect,
        clip_dim: u8,
    ) -> bool {
        let clip = self.video_tile.as_ref().and_then(|v| v.texture().cloned());
        let (bg, dim) = match clip {
            Some(t) => (Some(t), clip_dim),
            None => (self.bg_cache.best(self.selected_table), clip_dim.max(90)),
        };
        let Some(tex) = bg else {
            return false;
        };
        let size = tex.resolution_vec2();
        if size.x <= 0.0 || size.y <= 0.0 {
            return false;
        }
        painter.image(
            tex.id(),
            rect,
            super::tile_fit::fill_uv(size, rect.size()),
            egui::Color32::WHITE,
        );
        if dim > 0 {
            painter.rect_filled(rect, 0.0, egui::Color32::from_black_alpha(dim));
        }
        true
    }

    /// What the tile of table `idx` shows. The selected table plays its clip
    /// in its tile (unless the clip is behind the layout); otherwise the
    /// wheel when the tiles show wheels and the table has one; otherwise the
    /// table's picture, sharp for the selected table.
    pub(super) fn tile_art(&mut self, idx: usize) -> TileArt {
        let selected = idx == self.selected_table;
        if selected
            && !self.clip_behind()
            && let Some(v) = &self.video_tile
            && let Some(tex) = v.texture()
        {
            return TileArt {
                tex: Some(tex.clone()),
                backdrop: v.backdrop().cloned(),
                wheel: false,
            };
        }
        if self.tile_picture == super::tile_fit::TilePicture::Wheel
            && let Some(table) = self.tables.get(idx)
        {
            let path = table.path.clone();
            let download = (self.db.get_config("media_videos").as_deref() != Some("0"))
                .then(|| table.vps_id.clone())
                .flatten();
            if let Some(tex) = self.wheels.get(idx, &path, download.as_deref()) {
                return TileArt {
                    tex: Some(tex.clone()),
                    backdrop: None,
                    wheel: true,
                };
            }
        }
        TileArt {
            tex: if selected {
                self.bg_cache.best(idx)
            } else {
                self.bg_cache.thumb(idx).cloned()
            },
            backdrop: self.bg_cache.backdrop(idx).cloned(),
            wheel: false,
        }
    }

    /// The wheel layout. Same contract as [`App::paint_carousel`].
    pub(super) fn paint_wheel_bar(
        &mut self,
        ui: &mut egui::Ui,
        filtered: &[usize],
        launch_idx: &mut Option<usize>,
        drawn: &mut Vec<usize>,
    ) {
        let n = filtered.len();
        if n == 0 {
            return;
        }
        let p = theme::pal(ui.ctx());
        let target = filtered
            .iter()
            .position(|&i| i == self.selected_table)
            .unwrap_or(0) as f32;
        let dt = ui.input(|i| i.stable_dt).min(0.1);
        let pos =
            super::carousel::ring_step(self.carousel_pos, target, n, 1.0 - (-dt * 12.0).exp());
        let left = ((target - pos + n as f32 / 2.0).rem_euclid(n as f32) - n as f32 / 2.0).abs();
        self.carousel_pos = if left < 0.002 { target } else { pos };
        if left >= 0.002 {
            ui.ctx().request_repaint();
        }

        // idle fade: any input or a new selection brings the row back
        let alpha = self.idle_alpha(ui);

        let (rect, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, egui::Color32::BLACK);

        // the selected table's clip, else its backglass, filling the screen
        self.paint_selected_behind(&painter, rect, 0);

        // the wheel row
        let big = (rect.height() * 0.17).min(rect.width() * 0.26).max(48.0);
        // above the name strip: the selected wheel's bottom meets the top
        // of the name
        let info_h = super::launcher_ui::caption_height(rect);
        let row_y = rect.bottom() - info_h - big * 0.5;
        let band = egui::Rect::from_min_max(
            egui::pos2(rect.left(), row_y - big * 0.62),
            egui::pos2(rect.right(), rect.bottom()),
        );
        let fade = |c: egui::Color32| c.gamma_multiply(alpha);
        if alpha > 0.0 {
            painter.rect_filled(band, 0.0, fade(egui::Color32::from_black_alpha(150)));
        }
        let side = WHEEL_SIDE.min(((n as i64) - 1) / 2);
        let base = self.carousel_pos.round();
        let mut items: Vec<(f32, usize, egui::Rect)> = Vec::new();
        for k in -side..=side {
            let place = base + k as f32;
            let off = place - self.carousel_pos;
            let (scale, x) = wheel_slot(off);
            let fpos = (place as i64).rem_euclid(n as i64) as usize;
            let size = big * scale;
            let center = egui::pos2(rect.center().x + x * big, row_y + (big - size) * 0.3);
            let r = egui::Rect::from_center_size(center, egui::Vec2::splat(size));
            if r.right() < rect.left() || r.left() > rect.right() {
                continue;
            }
            items.push((off, fpos, r));
        }
        // far ones first, the selected one on top
        items.sort_by(|a, b| b.0.abs().total_cmp(&a.0.abs()));

        let mut clicked: Option<(usize, f32)> = None;
        for &(off, fpos, r) in items.iter().rev() {
            if alpha <= 0.0 {
                break;
            }
            let resp = ui.interact(r, ui.scope_id().with(("wheel", fpos)), egui::Sense::click());
            if resp.clicked() {
                clicked = Some((fpos, off));
                break;
            }
        }

        let allow_download = self.db.get_config("media_videos").as_deref() != Some("0");
        for &(off, fpos, r) in &items {
            let idx = filtered[fpos];
            drawn.push(fpos);
            if alpha <= 0.0 {
                continue;
            }
            let table = &self.tables[idx];
            let path = table.path.clone();
            let download = if allow_download {
                table.vps_id.clone()
            } else {
                None
            };
            let shade = (255.0 * (1.0 - 0.35 * off.abs().min(1.5))) as u8;
            let tint = fade(egui::Color32::from_gray(shade));
            let wheel = self.wheels.get(idx, &path, download.as_deref()).cloned();
            match wheel {
                Some(tex) => {
                    let fit = super::tile_fit::fit_rect(tex.resolution_vec2(), r);
                    painter.image(
                        tex.id(),
                        fit,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        tint,
                    );
                }
                None => {
                    // no wheel: a disc with the name
                    painter.circle_filled(r.center(), r.width() * 0.46, fade(p.surface));
                    painter.circle_stroke(
                        r.center(),
                        r.width() * 0.46,
                        egui::Stroke::new(2.0, fade(p.border)),
                    );
                    let galley = painter.layout(
                        self.tables[idx].name.clone(),
                        egui::FontId::proportional((r.width() * 0.11).max(9.0)),
                        tint,
                        r.width() * 0.8,
                    );
                    let at = r.center() - galley.size() / 2.0;
                    painter.galley(at, galley, tint);
                }
            }
        }

        // name and rating of the selected table
        if alpha > 0.0
            && let Some(t) = self.tables.get(self.selected_table)
        {
            super::launcher_ui::paint_caption(
                &painter,
                rect,
                t,
                target as usize + 1,
                n,
                &super::launcher_ui::CaptionColors {
                    name: fade(egui::Color32::WHITE),
                    stars: fade(super::launcher_ui::STAR_GOLD),
                    place: fade(egui::Color32::from_gray(170)),
                },
            );
        }

        if let Some((fpos, off)) = clicked {
            if off.abs() < 0.5 {
                *launch_idx = Some(filtered[fpos]);
            } else {
                self.selected_table = filtered[fpos];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tiles_fade_after_the_idle_delay() {
        assert_eq!(idle_alpha_after(0.0), 1.0);
        assert_eq!(idle_alpha_after(IDLE_S), 1.0);
        assert!((idle_alpha_after(IDLE_S + IDLE_FADE_S / 2.0) - 0.5).abs() < 1e-4);
        assert_eq!(idle_alpha_after(IDLE_S + IDLE_FADE_S + 0.01), 0.0);
        assert_eq!(idle_alpha_after(1000.0), 0.0);
    }

    #[test]
    fn layout_keys_round_trip_and_cycle() {
        for l in LauncherLayout::ALL {
            assert_eq!(LauncherLayout::from_key(Some(l.key())), l);
        }
        assert_eq!(LauncherLayout::from_key(None), LauncherLayout::Grid);
        assert_eq!(
            LauncherLayout::from_key(Some("carousel")),
            LauncherLayout::Carousel
        );
        let mut l = LauncherLayout::Grid;
        for _ in 0..LauncherLayout::ALL.len() {
            l = l.next();
        }
        assert_eq!(l, LauncherLayout::Grid);
    }

    #[test]
    fn the_selected_wheel_is_largest_and_neighbours_do_not_overlap() {
        let (s0, x0) = wheel_slot(0.0);
        assert_eq!((s0, x0), (1.0, 0.0));
        let mut prev_right = 0.5; // half the selected wheel
        for k in 1..=4 {
            let (s, x) = wheel_slot(k as f32);
            let (sl, xl) = wheel_slot(-(k as f32));
            assert!(s < s0 && (s - sl).abs() < 1e-6 && (x + xl).abs() < 1e-6);
            assert!(x - s / 2.0 >= prev_right - 0.02, "wheel {k} overlaps");
            prev_right = x + s / 2.0;
        }
    }
}
