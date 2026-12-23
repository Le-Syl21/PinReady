use super::tile_fit::paint_tile_picture;
use super::*;

/// Whether the cover windows (backglass, DMD, topper) let the pointer through.
///
/// Needed under Mutter, which otherwise hands a cover the pointer focus and
/// strands the arrow on the backglass (see `render_cover_viewports`). Never
/// on Windows: winit implements pass-through there by making the window
/// layered (`WS_EX_LAYERED | WS_EX_TRANSPARENT`) without ever calling
/// `SetLayeredWindowAttributes`, and an OpenGL window in that state is not
/// guaranteed to show what it renders — the likely reason a cabinet reported
/// the backglass blank on the first launch and then frozen on one picture
/// while browsing (`log_backglass_cover` tells the two apart). Windows has
/// no use for it anyway: the kiosk cursor is confined to the playfield
/// window with `ClipCursor`, so the pointer never reaches a cover.
const COVER_MOUSE_PASSTHROUGH: bool = !cfg!(target_os = "windows");

/// On Windows the backglass cover is drawn as an immediate viewport, inside the
/// playfield's own pass. As a deferred viewport it got its first pass when its
/// window was created and none after: a field log showed the cover painted
/// once, then silent while the selection moved through several tables. It
/// stayed on the first table's picture, or black when that first pass ran
/// before the picture was decoded. Immediate costs a second window draw per
/// playfield frame, which the launcher can afford; the static DMD and topper
/// covers stay deferred, one pass is all they need.
const BACKGLASS_COVER_IMMEDIATE: bool = cfg!(target_os = "windows");

impl App {
    pub(super) fn render_launcher(&mut self, ui: &mut egui::Ui) {
        // Install image loaders once
        egui_extras::install_image_loaders(ui.ctx());
        // Alt + underlined letter presses the header buttons (no mouse on
        // many cabinets); taken out of the input before navigation and search.
        // On a cabinet a short tap on Left Alt (the key keyboard encoders
        // send for the Lockbar button) opens the on-screen keyboard. Looked
        // at before the mnemonics take Alt + letter out of the input.
        let cabinet = self.view_mode == 1 || !self.rotation.is_none();
        let alt_tapped = ui.input(|i| self.alt_tap.feed(&i.events, std::time::Instant::now()));
        if alt_tapped
            && cabinet
            && !self.vpx_running.load(Ordering::Relaxed)
            && !self.launcher_input_suppressed()
        {
            self.toggle_vkbd();
        }
        let mut mn = super::mnemonic::Mnemonics::begin(ui.ctx());

        // About window: painted on top of everything when open.
        self.render_about_window(ui.ctx());

        self.process_index();
        self.process_vpinplay();
        self.process_bg_extraction();
        self.refresh_vps_links_while_scanning();
        self.process_catalog_refresh();
        self.run_housekeeping();
        self.process_vbs_extraction();
        self.process_b2s_dmd();
        self.process_rebuild_clear();
        self.process_cover_info();
        self.process_preview_audio(ui.ctx());
        self.process_preview_video(ui.ctx());
        self.process_bg_screen(ui.ctx());
        // Process VPX status before the joystick handler so the post-exit
        // input grace window (armed in `process_vpx_status`) is already set
        // on the very first frame `vpx_running` reads false — otherwise the
        // exit button leaks one frame of nav before suppression kicks in.
        self.process_vpx_status(ui.ctx());
        self.handle_launcher_joystick(ui);
        self.process_update_check();
        self.process_pinready_update_check(ui.ctx());
        // Only repaint when needed: bg extraction in progress, VPX running, joystick connected, or update in progress
        if self.bg_rx.is_some()
            || self.index_rx.is_some()
            || self.vpinplay_rx.is_some()
            || self.vpx_running.load(Ordering::Relaxed)
            || self.joystick_rx.is_some()
            || self.update_downloading
            || self.update_check_rx.is_some()
            || self.catalog_refresh_rx.is_some()
        {
            ui.ctx().request_repaint();
        }

        // Keyboard + (cabinet-only) mouse wheel nav. The collection
        // and string-vs-enum mapping live in `launcher_input` so this
        // call site stays a one-liner. Joystick events go through the
        // same `apply_launcher_action` dispatch from
        // `handle_launcher_joystick`.
        if !self.vpx_running.load(Ordering::Relaxed) {
            if self.launcher_input_suppressed() {
                // Drop what is queued rather than merely skipping our own
                // reader: the exit key that closed VPX is still in flight,
                // and anything left in the queue fires the moment the window
                // closes — which is the bug this window exists to prevent.
                ui.input_mut(|i| i.events.clear());
            } else if !self.tables.is_empty() {
                for action in
                    launcher_input::collect_actions(ui, self.rotation, self.table_filter.is_empty())
                {
                    self.apply_launcher_action(action, ui.ctx());
                }
            }
        }

        // Window placement handled via ViewportBuilder::with_monitor (main PF)
        // and render_cover_viewports (BG/DMD/Topper).

        // The launcher draws straight on the root Ui, with no panel behind
        // it: give it the theme's ground, or the clear color shows through.
        let ground = ui.max_rect();
        ui.painter()
            .rect_filled(ground, 0.0, theme::pal(ui.ctx()).bg);

        // Header size: 2% of the window's smaller side, rounded up to the
        // next integer. Scales with the screen — readable on 4K cabinet PFs,
        // compact on desktop/windowed. The smaller side, not the height: a
        // rotated playfield is tall and narrow, and a header sized on its
        // height ran out of width.
        let h_size = (ui.available_height().min(ui.available_width()) * 0.02).ceil();
        if self.header_visible(ui.ctx()) {
            ui.add_space(6.0);
        }
        // The row is laid out in three parts, each in its own child Ui: the
        // toolbar and Rebuild on the left, Configuration and Quit on the
        // right, and the search field in the middle, centred between them
        // and as wide as what is typed. The side groups are drawn first so
        // the middle knows how much room is left.
        let hrow_w = ui.available_size_before_wrap().x;
        let row_h = (h_size * 1.8).max(ui.spacing().interact_size.y);
        // On a cabinet the header only shows while the mouse is in use, Alt is
        // held (to read the underlined letters) or a search is typed: the
        // tables get the whole screen. The Alt shortcuts work either way.
        let show_header = self.header_visible(ui.ctx());
        // When the buttons leave the search field too little room (a rotated
        // playfield, a narrow window), the header takes two rows: the
        // toolbar, Rebuild, updates, Configuration and Quit on the first,
        // sort, view and the search on the second. Decided from the previous
        // frame's measure: the buttons are only measured once drawn.
        let two_rows_id = egui::Id::unique("launcher_header_two_rows");
        let two_rows: bool = ui.ctx().data(|d| d.get_temp(two_rows_id)).unwrap_or(false);
        let rows = if two_rows { 2.0 } else { 1.0 };
        let (row_rect, _) = ui.allocate_exact_size(
            egui::vec2(hrow_w, if show_header { row_h * rows } else { 0.0 }),
            egui::Sense::hover(),
        );
        let row_rect_full = row_rect;
        let row_rect = egui::Rect::from_min_size(row_rect.min, egui::vec2(hrow_w, row_h));
        let ctx = ui.ctx().clone();
        let p = theme::pal(&ctx);
        let header_button = |text: egui::WidgetText| {
            egui::Button::new(text)
                .fill(egui::Color32::TRANSPARENT)
                .stroke(egui::Stroke::new(1.0, p.border))
        };
        // label with its underlined Alt letter
        let m_text =
            |m: &super::mnemonic::Mnemonic, ui: &egui::Ui| m.widget_text(ui, p.text, Some(h_size));

        let mut left = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(row_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        if !show_header {
            left.set_invisible();
        }
        // The DMD wordmark when the row has room for it (a rotated
        // playfield is narrow, the search field matters more).
        // With two rows it is centred on the first one instead, drawn once the
        // side groups are placed.
        let logo_pitch = (h_size * 0.17).max(2.0);
        let logo_size = theme::dmd_size("PINREADY", logo_pitch);
        let show_logo = hrow_w > 900.0 || two_rows;
        if show_logo && !two_rows {
            theme::dmd_wordmark(&mut left, logo_pitch);
            left.add_space(12.0);
        }
        // Toolbar toggles (theme + rotation + info). The version string
        // used to sit here but ate too much width on rotated viewports; it
        // now lives inside the About window opened by the info icon.
        self.toolbar_toggles(&ctx, &mut left, h_size);
        left.add_space(16.0);

        // Sort, view, Rebuild and the updates go on the second row with the
        // search when there are two rows (the first keeps the toolbar, the
        // centred wordmark, Keyboard, Configuration and Quit). Their width is measured either way, so that the choice
        // of one or two rows does not depend on where they were drawn.
        let mut second = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(egui::Rect::from_min_size(
                    row_rect.min + egui::vec2(0.0, row_h),
                    egui::vec2(hrow_w, row_h),
                ))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        if !show_header || !two_rows {
            second.set_invisible();
        }
        let sv: &mut egui::Ui = if two_rows { &mut second } else { &mut left };
        let sv_start = sv.cursor().left();

        // Sort order: one button that goes through the choices (the S key
        // does the same). Favourites are toggled with F or the ball-launch
        // button, ratings 0 to 5 with the number keys.
        let sort_label = format!("{}: {}", t!("launcher_sort"), self.sort_mode.label());
        let m = mn.pick(&sort_label, &t!("launcher_sort", locale = "en"));
        let r = m.tooltip(sv.add(header_button(m_text(&m, sv))));
        if r.clicked() || mn.hit(&m) {
            self.cycle_sort();
        }

        // Layout: grid, carousel, wheels, arcade
        let view_label = format!("{}: {}", t!("launcher_view"), self.launcher_layout.label());
        let m = mn.pick(&view_label, &t!("launcher_view", locale = "en"));
        let r = m.tooltip(sv.add(header_button(m_text(&m, sv))));
        if r.clicked() || mn.hit(&m) {
            self.launcher_layout = self.launcher_layout.next();
            self.scroll_to_selected = true;
            // the clip is decoded at the size the layout shows it
            self.video_last_idx = None;
            let _ = self
                .db
                .set_config("launcher_layout", self.launcher_layout.key());
        }

        // Rebuild button: single click, flushes backglass +
        // vbs_patches caches and re-scans from scratch. The
        // mtime-invalidation inside `scan_tables` already
        // handles "new tables" and "source file changed"
        // cases transparently on every scan.
        let m = mn.pick(
            &t!("launcher_rebuild"),
            &t!("launcher_rebuild", locale = "en"),
        );
        let r = m.tooltip(sv.add(header_button(m_text(&m, sv))));
        if r.clicked() || mn.hit(&m) {
            log::info!("Rebuild: flushing backglass + vbs_patches caches, full re-scan");
            self.start_rebuild();
        }

        // Update counter — surfaces tables flagged `update_available` by the
        // catalog worker. The per-card badge is the primary affordance.
        // Update buttons/progress used to live in this row, but any
        // transition (available → downloading → gone) resized it and
        // shifted the other buttons around: they render as full-width
        // banners below the header, see `render_update_banners`.
        // A button, Alt+U without a mouse: it goes to the next table that has
        // an update, so a cabinet can find them.
        let updates = self.tables.iter().filter(|t| t.update_available).count();
        if updates > 0 {
            let n = updates.to_string();
            let (label, english) = if updates == 1 {
                (
                    t!("launcher_updates_one", n = n),
                    t!("launcher_updates_one", n = n, locale = "en"),
                )
            } else {
                (
                    t!("launcher_updates_many", n = n),
                    t!("launcher_updates_many", n = n, locale = "en"),
                )
            };
            let m = mn.pick(&format!("↑ {label}"), &english);
            let r = sv
                .add(header_button(m.widget_text(sv, p.info, Some(h_size))))
                .on_hover_text(format!(
                    "{}{}",
                    t!("launcher_updates_next"),
                    m.hint().map(|h| format!(" ({h})")).unwrap_or_default()
                ));
            if r.clicked() || mn.hit(&m) {
                self.select_next_update();
            }
        }
        let sv_end = sv.min_rect().right().max(sv_start);
        let sv_w = sv_end - sv_start + sv.spacing().item_spacing.x;
        let left_end = left.min_rect().right();

        let mut right = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(row_rect)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        if !show_header {
            right.set_invisible();
        }
        // Configuration takes its letter before Quit (Alt+C in most languages)
        let m_config = mn.pick(
            &t!("launcher_config"),
            &t!("launcher_config", locale = "en"),
        );
        let m_quit = mn.pick(&t!("launcher_quit"), &t!("launcher_quit", locale = "en"));
        // after Configuration and Quit, so they keep their letters
        let m_kbd = mn.pick(
            &t!("launcher_keyboard"),
            &t!("launcher_keyboard", locale = "en"),
        );
        let m_problem = mn.pick(
            &t!("launcher_problem"),
            &t!("launcher_problem", locale = "en"),
        );
        let r = m_quit.tooltip(right.add(header_button(m_text(&m_quit, &right))));
        if r.clicked() || mn.hit(&m_quit) {
            self.quit_launcher(&ctx);
        }
        let r = m_config.tooltip(right.add(header_button(m_text(&m_config, &right))));
        if r.clicked() || mn.hit(&m_config) {
            // Signal main.rs to relaunch this eframe session in
            // Wizard mode with a fresh viewport (windowed on the
            // primary display), then close this one. Cover
            // viewports go first to keep the Mutter destruction
            // order deterministic — same reason as in
            // `quit_launcher`.
            // Stop any currently-playing table preview audio
            // before the mode switch so the user doesn't hear
            // it linger into the wizard. The audio thread
            // itself stays alive — the wizard needs it for
            // its test sequence.
            if let Some(tx) = &self.audio_cmd_tx {
                let _ = tx.send(AudioCommand::PreviewStop);
                let _ = tx.send(AudioCommand::StopAll);
            }
            self.preview_playing = false;
            self.preview_due_at = None;
            crate::app::request_mode_switch(AppMode::Wizard);
            Self::close_cover_viewports(&ctx);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        // On-screen keyboard, for a search without a keyboard (also the
        // chip in the corner, the Lockbar button, a tap on Left Alt).
        let r = right
            .add(header_button(m_text(&m_kbd, &right)))
            .on_hover_text(self.vkbd_tooltip(&m_kbd));
        if r.clicked() || mn.hit(&m_kbd) {
            self.toggle_vkbd();
        }
        // Something wrong with the selected table: pick what from a list
        // (also the coin button).
        let r = right
            .add(header_button(m_text(&m_problem, &right)))
            .on_hover_text(t!(
                "launcher_problem_tip",
                keys = m_problem.hint().unwrap_or_default()
            ));
        if (r.clicked() || mn.hit(&m_problem)) && !self.vpx_running.load(Ordering::Relaxed) {
            self.open_problem_dialog();
        }
        let right_start = right.min_rect().left();
        if show_header && show_logo && two_rows {
            let logo_rect = egui::Rect::from_center_size(
                egui::pos2(row_rect.center().x, row_rect.center().y),
                logo_size,
            );
            // only between the side groups, never over them (narrow window)
            if logo_rect.left() > left_end + 12.0 && logo_rect.right() < right_start - 12.0 {
                let mut logo = ui.new_child(egui::UiBuilder::new().max_rect(logo_rect));
                theme::dmd_wordmark(&mut logo, logo_pitch);
            }
        }

        // Search: a magnifier and a field that grows with what is typed (or
        // with the hint while empty), between a minimum and a maximum, and
        // centred on the row unless the side groups push it off-centre.
        let search_font = (h_size - 2.0).max(1.0);
        let hint = t!("launcher_search", count = self.tables.len()).to_string();
        let shown = if self.table_filter.is_empty() {
            hint.clone()
        } else {
            self.table_filter.clone()
        };
        let text_w = ui
            .painter()
            .layout_no_wrap(
                shown,
                egui::FontId::proportional(search_font),
                egui::Color32::WHITE,
            )
            .size()
            .x;
        let gap = h_size;
        let icon_w = h_size * 1.6;
        // A field narrower than this reads badly: below it, second row.
        let comfortable = h_size * 12.0;
        let first_row_w = (left_end - row_rect.left()) + (row_rect.right() - right_start);
        // The wordmark is on the left of a single row, so in `first_row_w`;
        // centred with two rows, it is added so both measures agree
        let buttons_w = first_row_w
            + if two_rows {
                sv_w + if show_logo { logo_size.x + 12.0 } else { 0.0 }
            } else {
                0.0
            };
        let want_two = buttons_w + 2.0 * gap + icon_w + comfortable > hrow_w;
        if want_two != two_rows {
            ui.ctx().data_mut(|d| d.insert_temp(two_rows_id, want_two));
            ui.ctx().request_repaint();
        }
        let (left_end, right_start, search_top) = if two_rows {
            (sv_end, row_rect_full.right(), row_rect.top() + row_h)
        } else {
            (left_end, right_start, row_rect.top())
        };
        let room = (right_start - left_end - 2.0 * gap - icon_w).max(0.0);
        let field_w = (text_w + h_size * 2.5)
            .clamp(h_size * 7.0, h_size * 30.0)
            .min(room);
        let total_w = icon_w + field_w;
        let lo = left_end + gap;
        let hi = (right_start - gap - total_w).max(lo);
        let x0 = (row_rect.center().x - total_w / 2.0).clamp(lo, hi);
        let mut center = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(egui::Rect::from_min_size(
                    egui::pos2(x0, search_top),
                    egui::vec2(total_w, row_h),
                ))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        if !show_header {
            center.set_invisible();
        }
        center.label(egui::RichText::new("🔎").size(h_size));
        // Scoped visuals tweak — thicker + lighter bg_stroke so the search
        // frame is visible on glossy / bright pincab playfields. The default
        // inactive stroke is gray(60), which washes out; we force a brighter
        // light-gray + 3px width on all widget states.
        let search_resp = center
            .scope(|ui| {
                let stroke = egui::Stroke::new(3.0, p.text_muted);
                let v = ui.visuals_mut();
                v.widgets.inactive.bg_stroke = stroke;
                v.widgets.hovered.bg_stroke = stroke;
                v.widgets.active.bg_stroke = stroke;
                v.widgets.noninteractive.bg_stroke = stroke;
                v.widgets.open.bg_stroke = stroke;
                ui.add(
                    egui::TextEdit::singleline(&mut self.table_filter)
                        .font(egui::FontId::proportional(search_font))
                        .hint_text(egui::RichText::new(hint).size(search_font))
                        .desired_width(field_w),
                )
            })
            .inner;
        let mut filter_changed = false;
        if search_resp.changed() {
            self.table_filter_lower = self.table_filter.to_lowercase();
            filter_changed = true;
        }

        // Type-anywhere-to-search: when no text field has focus
        // and a printable character is typed, append it to the
        // filter and grab focus on the search bar so the next
        // keystrokes go directly into the field. Skipped while
        // VPX is running (game owns the input) and while a text
        // edit already has focus (avoid double-insertion: the
        // TextEdit will consume the same Event::Text natively).
        if !ui.ctx().text_edit_focused()
            && self.problem_dialog.is_none()
            && !self.vpx_running.load(Ordering::Relaxed)
        {
            let typed: String = ui.input(|i| {
                i.events
                    .iter()
                    .filter_map(|e| match e {
                        egui::Event::Text(s) => Some(s.as_str()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join("")
            });
            let mut appended: String = typed.chars().filter(|c| !c.is_control()).collect();
            // F, + and - are hot keys while the search is empty (favourite,
            // rating): they must not start a search.
            if self.table_filter.is_empty() && launcher_input::is_hotkey_text(&appended) {
                appended.clear();
            }
            if !appended.is_empty() {
                self.table_filter.push_str(&appended);
                self.table_filter_lower = self.table_filter.to_lowercase();
                filter_changed = true;
                // Place the caret at the end of the buffer so
                // subsequent typing appends instead of inserting
                // before the freshly-typed characters.
                let id = search_resp.id;
                let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
                let end = self.table_filter.chars().count();
                state
                    .cursor
                    .set_char_range(Some(egui::text::CCursorRange::one(
                        egui::text::CCursor::new(end),
                    )));
                state.store(ui.ctx(), id);
                search_resp.request_focus();
            }
        }

        // When the filter changes, snap the selection to the first match
        // (see `search_edited`).
        if filter_changed {
            self.search_edited();
        }

        // The on-screen keyboard and the chip that opens it.
        if !self.vpx_running.load(Ordering::Relaxed) {
            self.render_vkbd(&ctx, ground, h_size, &m_kbd);
            self.render_problem_dialog(&ctx, h_size);
        }

        if show_header {
            ui.add_space(8.0);
        }

        // Full-width update banners (one per pending update). Rendering
        // below the header keeps the button row stable — the header never
        // shifts when an update appears or completes.
        self.render_update_banners(ui, &mut mn);

        // VPX loading overlay — show spinner/progress but don't return, viewports need to render below
        let vpx_loading =
            self.vpx_running.load(Ordering::Relaxed) && !self.vpx_loading_msg.is_empty();
        if vpx_loading {
            ui.vertical_centered(|ui| {
                ui.add_space(40.0);
                if let Some(pct) = self.vpx_loading_pct {
                    ui.add(
                        egui::ProgressBar::new(pct)
                            .text(&self.vpx_loading_msg)
                            .desired_width(400.0),
                    );
                } else {
                    ui.spinner();
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new(&self.vpx_loading_msg)
                            .size(18.0)
                            .strong(),
                    );
                }
            });
        }

        // VPX error popup. A `Modal`, not a `Window`: it takes an
        // input-grabbing layer above everything else in this viewport, so
        // nothing painted afterwards can end up in front of it.
        if self.vpx_error_log.is_some() {
            let mut close = false;
            // Keyboard first. A cabinet often has no mouse at all, and a
            // report nobody can act on is a report nobody sends.
            let (esc, copy_key, save_key) = ui.ctx().input_mut(|i| {
                (
                    i.consume_key(egui::Modifiers::NONE, egui::Key::Escape),
                    i.consume_key(egui::Modifiers::CTRL, egui::Key::C),
                    i.consume_key(egui::Modifiers::CTRL, egui::Key::S),
                )
            });
            if let Some(log) = self.vpx_error_log.clone() {
                if copy_key {
                    ui.ctx().output_mut(|o| {
                        o.commands.push(egui::OutputCommand::CopyText(log.clone()))
                    });
                    self.vpx_error_copied_at = Some(std::time::Instant::now());
                    self.vpx_error_saved = None;
                }
                if save_key {
                    self.vpx_error_saved = save_error_log(&log);
                }
            }
            close |= esc;
            egui::Modal::new(egui::Id::unique("vpx-error-modal")).show(ui.ctx(), |ui| {
                ui.set_max_width(720.0);
                ui.label(
                    egui::RichText::new(t!("launcher_vpx_crashed").to_string())
                        .size(16.0)
                        .strong()
                        .color(egui::Color32::RED),
                );
                ui.add_space(8.0);
                if let Some(log) = self.vpx_error_log.clone() {
                    // Both scrollbars stay visible: egui's default
                    // `AlwaysHidden` only shows them on hover, easy to miss
                    // on a kiosk screen. Horizontal too — log lines carry
                    // long paths, and wrapping them makes a stack of
                    // aligned entries unreadable.
                    egui::ScrollArea::both()
                        .max_height(300.0)
                        .auto_shrink([false, false])
                        .scroll_bar_visibility(
                            egui::scroll_area::ScrollBarVisibility::AlwaysVisible,
                        )
                        .show(ui, |ui| {
                            let job = highlight_error_keywords(&log, ui.style());
                            ui.add(egui::Label::new(job).wrap_mode(egui::TextWrapMode::Extend));
                        });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        // Confirmation flash: a clipboard write leaves no
                        // trace on screen, so a working button and a dead one
                        // look exactly alike — which is the doubt a field
                        // report just described.
                        const FLASH: f32 = 0.9;
                        let flashing = self
                            .vpx_error_copied_at
                            .is_some_and(|t| t.elapsed().as_secs_f32() < FLASH);
                        let copy_label = if flashing {
                            format!("✔ {}", t!("launcher_error_copy"))
                        } else {
                            format!("{} (Ctrl+C)", t!("launcher_error_copy"))
                        };
                        let mut copy_btn = egui::Button::new(copy_label);
                        if flashing {
                            copy_btn = copy_btn
                                .fill(theme::pal(ui.ctx()).tint(theme::pal(ui.ctx()).success, 120));
                            // Keep repainting so it fades on its own, even if
                            // nothing else ever moves.
                            ui.ctx().request_repaint();
                        }
                        if ui
                            .add(copy_btn)
                            .on_hover_text(t!("launcher_error_copy_hint").to_string())
                            .clicked()
                        {
                            ui.ctx().output_mut(|o| {
                                o.commands.push(egui::OutputCommand::CopyText(log.clone()))
                            });
                            self.vpx_error_copied_at = Some(std::time::Instant::now());
                            self.vpx_error_saved = None;
                        }
                        if ui
                            .button(format!("{} (Ctrl+S)", t!("launcher_error_save")))
                            .on_hover_text(t!("launcher_error_save_hint").to_string())
                            .clicked()
                        {
                            self.vpx_error_saved = save_error_log(&log);
                        }
                        if ui
                            .button(format!("{} (Esc)", t!("launcher_close")))
                            .clicked()
                        {
                            close = true;
                        }
                    });
                    match &self.vpx_error_saved {
                        Some(Ok(path)) => {
                            ui.label(
                                egui::RichText::new(
                                    t!("launcher_error_saved", path = path.as_str()).to_string(),
                                )
                                .color(theme::pal(ui.ctx()).success),
                            );
                        }
                        Some(Err(e)) => {
                            ui.label(
                                egui::RichText::new(
                                    t!("launcher_error_save_failed", error = e.as_str())
                                        .to_string(),
                                )
                                .color(egui::Color32::LIGHT_RED),
                            );
                        }
                        None => {}
                    }
                } else {
                    ui.add_space(8.0);
                    if ui.button(t!("launcher_close").to_string()).clicked() {
                        close = true;
                    }
                }
            });
            if close {
                self.vpx_error_log = None;
                self.vpx_error_saved = None;
                self.vpx_error_copied_at = None;
            }
        }

        if self.tables.is_empty() {
            ui.label(t!("launcher_no_tables").to_string());
            return;
        }

        // Table grid with backglass images
        let mut launch_idx: Option<usize> = None;
        let mut fav_toggle: Option<usize> = None;
        let mut problem_open: Option<usize> = None;
        let mut rate_set: Option<(usize, u8)> = None;
        // The picture area takes the tile shape chosen on the Tables page;
        // the name and rating below keep their 120 px.
        let card_width = 400.0;
        let img_height = (card_width - 8.0) / self.tile_shape.ratio() + 8.0;
        let card_height = img_height + 120.0;
        let card_spacing = 8.0;
        let available_width = ui.available_width();
        let cols = ((available_width / (card_width + card_spacing)) as usize).max(1);
        // the magna buttons jump a row in the grid, CAROUSEL_JUMP tables in the carousel
        self.launcher_cols = if self.launcher_layout != super::layouts::LauncherLayout::Grid {
            super::carousel::CAROUSEL_JUMP
        } else {
            cols
        };
        let row_height = card_height + card_spacing;

        // Extra keyboard navigation for long lists.
        // Home/End jump to first/last table. PageUp/PageDown jump by one
        // viewport worth of rows, keeping alignment consistent with joystick nav.
        if !self.vpx_running.load(Ordering::Relaxed) {
            let home = ui.input(|i| i.key_pressed(egui::Key::Home));
            let end = ui.input(|i| i.key_pressed(egui::Key::End));
            let page_up = ui.input(|i| i.key_pressed(egui::Key::PageUp));
            let page_down = ui.input(|i| i.key_pressed(egui::Key::PageDown));

            if home {
                self.selected_table = 0;
                self.scroll_to_selected = true;
            }
            if end {
                self.selected_table = self.tables.len().saturating_sub(1);
                self.scroll_to_selected = true;
            }

            if page_up || page_down {
                let visible_rows = (ui.available_height() / row_height).floor().max(1.0) as usize;
                let page_size = visible_rows.saturating_mul(cols).max(1);
                if page_up {
                    self.selected_table = self.selected_table.saturating_sub(page_size);
                }
                if page_down {
                    self.selected_table = self
                        .selected_table
                        .saturating_add(page_size)
                        .min(self.tables.len().saturating_sub(1));
                }
                self.scroll_to_selected = true;
            }
        }

        // Boost line-based mouse wheel input so stronger wheel flicks scroll farther.
        // Keep trackpad behavior untouched (trackpads usually report point deltas).
        let line_wheel_strength: f32 = ui.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Line,
                        delta,
                        ..
                    } => Some(delta.y.abs()),
                    _ => None,
                })
                .sum()
        });
        let wheel_boost = (1.0 + line_wheel_strength * 1.25).clamp(1.0, 8.0);

        let mut scroll_area = egui::ScrollArea::vertical()
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
            .wheel_scroll_multiplier(egui::vec2(1.0, wheel_boost));

        // Compute the filtered grid once — both the scroll-target
        // calculation and the rendering closure need it. Without this,
        // `selected_row = self.selected_table / cols` would index into
        // the unfiltered grid and scroll to the wrong y-offset when a
        // search is active.
        // `visible_indices` also applies the sort order, so the cards follow
        // the sort button and the joystick navigation sees the same order.
        let filtered: Vec<usize> = self.visible_indices();

        // Auto-scroll to selected table when navigating with joystick.
        // Keep the selected row centered in the viewport; clamp at start/end
        // so we don't scroll past the content. Skip the scroll reset when the
        // computed target_y hasn't changed (horizontal flipper inside a row,
        // or row change that clamps to the same max_top on the last rows) —
        // repeatedly calling vertical_scroll_offset with the same value
        // causes visible reflow.
        if self.scroll_to_selected {
            self.scroll_to_selected = false;
            let selected_pos = filtered
                .iter()
                .position(|&i| i == self.selected_table)
                .unwrap_or(0);
            let selected_row = selected_pos / cols;
            let total_rows = filtered.len().div_ceil(cols);
            let visible_rows = (ui.available_height() / row_height).floor() as usize;
            let half = visible_rows / 2;
            let top_row = selected_row
                .saturating_sub(half)
                .min(total_rows.saturating_sub(visible_rows));
            let target_y = top_row as f32 * row_height;
            if self.last_scroll_target != Some(target_y) {
                self.last_scroll_target = Some(target_y);
                scroll_area = scroll_area.vertical_scroll_offset(target_y);
            }
        }

        // Positions (in `filtered`) of the cards drawn on screen this frame.
        let mut visible_pos: Vec<usize> = Vec::new();
        use super::layouts::LauncherLayout;
        if self.launcher_layout != LauncherLayout::Grid {
            match self.launcher_layout {
                LauncherLayout::Wheels => {
                    self.paint_wheel_bar(ui, &filtered, &mut launch_idx, &mut visible_pos)
                }
                LauncherLayout::Arcade => {
                    self.paint_arcade(ui, &filtered, &mut launch_idx, &mut visible_pos)
                }
                l if l.card_fx().is_some() => {
                    let fx = l.card_fx().expect("checked");
                    self.paint_cards(fx, ui, &filtered, &mut launch_idx, &mut visible_pos)
                }
                _ => self.paint_carousel(ui, &filtered, &mut launch_idx, &mut visible_pos),
            }
        } else {
            // With the clip behind the grid, the tiles fade out when left
            // alone and the clip is no longer darkened.
            let mut alpha = 1.0;
            if self.clip_behind() {
                alpha = self.idle_alpha(ui);
                // What is left below the header and the banners: the clip is
                // painted after them, so the panel's whole rect (`max_rect`)
                // covered the header, which stayed clickable but invisible.
                let r = ui.available_rect_before_wrap();
                let dim = (f32::from(super::layouts::CLIP_DIM) * alpha) as u8;
                self.paint_selected_behind(&ui.painter_at(r), r, dim);
            }
            // faded tiles take no click: the tap that brings them back must
            // not launch the table under it
            let sense = if alpha > 0.0 {
                egui::Sense::click()
            } else {
                egui::Sense::hover()
            };
            scroll_area.show(ui, |ui| {
                ui.multiply_opacity(alpha);
                for row_start in (0..filtered.len()).step_by(cols) {
                    // Center the row
                    let row_count = (filtered.len() - row_start).min(cols);
                    let row_width = row_count as f32 * (card_width + 8.0) - 8.0;
                    let left_pad = ((available_width - row_width) / 2.0).max(0.0);

                    ui.horizontal(|ui| {
                        ui.add_space(left_pad);
                        for col in 0..cols {
                            let fi = row_start + col;
                            if fi >= filtered.len() {
                                break;
                            }
                            let idx = filtered[fi];

                            let (rect, response) = ui.allocate_exact_size(
                                egui::vec2(card_width, card_height),
                                sense,
                            );
                            // Off-screen cards are not painted: with thousands of tables
                            // the text of every placeholder tile used to be laid out and
                            // tessellated on each frame, which froze the whole interface
                            // while the pictures were being rebuilt.
                            if ui.is_rect_visible(rect) {
                                visible_pos.push(fi);
                            } else {
                                continue;
                            }

                            // Only let hover drive selection when the cursor is actively
                            // moving. If the user presses a flipper/magna (no mouse motion),
                            // joystick/keyboard navigation wins and the stale hover doesn't
                            // snap selected_table back under the cursor.
                            let mouse_moved_recently = ui
                                .ctx()
                                .input(|i| i.pointer.time_since_last_movement() < 0.3);
                            if response.hovered() && mouse_moved_recently {
                                self.selected_table = idx;
                            }
                            if response.clicked() {
                                launch_idx = Some(idx);
                            }

                            let art = self.tile_art(idx);
                            let table = &self.tables[idx];
                            let painter = ui.painter_at(rect);
                            let is_selected = idx == self.selected_table;

                            // Card background: the selected table glows in the
                            // DMD's orange, as if its playfield lights came on.
                            let p = theme::pal(ui.ctx());
                            let bg_color = if is_selected {
                                p.tint(p.accent, 48)
                            } else if response.hovered() {
                                p.raised
                            } else {
                                p.surface
                            };
                            // a wheel floats on its own: only the selected or
                            // hovered tile keeps its glow behind it
                            let floating = art.wheel
                                && art.tex.is_some()
                                && !is_selected
                                && !response.hovered();
                            if !floating {
                                painter.rect_filled(rect, 8.0, bg_color);
                            }

                            // Selection border (inside to avoid clipping by painter_at)
                            if is_selected {
                                painter.rect_stroke(
                                    rect,
                                    8.0,
                                    egui::Stroke::new(4.0, p.accent),
                                    egui::StrokeKind::Inside,
                                );
                            } else if !floating {
                                painter.rect_stroke(
                                    rect,
                                    8.0,
                                    egui::Stroke::new(1.0, p.border),
                                    egui::StrokeKind::Inside,
                                );
                            }

                            // Backglass image (centered in image area)
                            let img_area = egui::Rect::from_min_size(
                                rect.min + egui::vec2(4.0, 4.0),
                                egui::vec2(card_width - 8.0, img_height - 8.0),
                            );
                            if let Some(tex) = &art.tex {
                                if art.wheel {
                                    super::tile_fit::paint_wheel(
                                        &painter,
                                        tex,
                                        img_area,
                                        egui::Color32::WHITE,
                                    );
                                } else {
                                    paint_tile_picture(
                                        ui,
                                        tex,
                                        img_area,
                                        self.tile_fit,
                                        self.tile_bands,
                                        art.backdrop.as_ref(),
                                    );
                                }
                            } else if table.has_bg {
                                // the picture is still on its way
                                painter.rect_filled(img_area, 4.0, p.bg);
                            } else {
                                // Localized "missing image" placeholder. Tells the user
                                // exactly which two filenames they can drop in to fix
                                // it. Rendered live rather than pre-generated so the
                                // hint re-localizes when the user switches language.
                                painter.rect_filled(img_area, 4.0, p.bg);
                                let cx = img_area.center().x;
                                let h = img_area.height();
                                painter.text(
                                    egui::pos2(cx, img_area.min.y + h * 0.30),
                                    egui::Align2::CENTER_CENTER,
                                    t!("launcher_missing_title", table = table.name.clone()),
                                    egui::FontId::proportional(18.0),
                                    p.text_muted,
                                );
                                painter.text(
                                    egui::pos2(cx, img_area.min.y + h * 0.52),
                                    egui::Align2::CENTER_CENTER,
                                    t!("launcher_missing_hint_launcher"),
                                    egui::FontId::proportional(14.0),
                                    p.text_faint,
                                );
                                painter.text(
                                    egui::pos2(cx, img_area.min.y + h * 0.68),
                                    egui::Align2::CENTER_CENTER,
                                    t!("launcher_missing_hint_b2s"),
                                    egui::FontId::proportional(14.0),
                                    p.text_faint,
                                );
                            }

                            // Table name (centered, bigger, bold)
                            let text_center = egui::pos2(
                                rect.center().x,
                                rect.min.y + img_height + (card_height - img_height) / 2.0,
                            );
                            painter.text(
                                text_center,
                                egui::Align2::CENTER_CENTER,
                                &table.name,
                                egui::FontId::new(24.0, egui::FontFamily::Proportional),
                                if is_selected { p.accent_text } else { p.text },
                            );

                            // Favourite star (right, big and bright when set) and
                            // rating (bottom-left, five stars with the empty ones in
                            // black so the scale is visible; a fraction of a star is
                            // a fraction of its surface: 3.2 stars). Painted shapes
                            // (no font needed), both clickable and allocated after
                            // the card so a click on them is not a click on the
                            // card (which launches the table).
                            let fav_center = egui::pos2(img_area.max.x - 30.0, img_area.max.y - 34.0);
                            let fav_resp = ui.interact(
                                egui::Rect::from_center_size(fav_center, egui::vec2(52.0, 52.0)),
                                ui.scope_id().with(("favorite", idx)),
                                sense,
                            );
                            if table.user.favorite {
                                // A glow, then a big bright star with a pale heart.
                                painter.circle_filled(fav_center, 30.0, STAR_GOLD.gamma_multiply(0.22));
                                painter.circle_filled(fav_center, 24.0, STAR_GOLD.gamma_multiply(0.38));
                                paint_star(&painter, fav_center, 21.0, STAR_BRIGHT);
                                paint_star(
                                    &painter,
                                    fav_center,
                                    9.0,
                                    egui::Color32::from_rgb(255, 248, 200),
                                );
                            } else if is_selected || fav_resp.hovered() {
                                painter.circle_filled(
                                    fav_center,
                                    17.0,
                                    egui::Color32::from_black_alpha(160),
                                );
                                let color = if fav_resp.hovered() {
                                    STAR_GOLD.gamma_multiply(0.8)
                                } else {
                                    egui::Color32::from_gray(110)
                                };
                                paint_star(&painter, fav_center, 13.0, color);
                            }
                            if fav_resp.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if fav_resp.clicked() {
                                fav_toggle = Some(idx);
                            }
                            // The community rating (VPinPlay), when there is one.
                            let community = table
                                .vps_id
                                .as_ref()
                                .and_then(|id| self.community.get(id))
                                .map(|r| r.avg);
                            if table.user.rating_tenths > 0 || is_selected || community.is_some() {
                                const STEP: f32 = 22.0;
                                let row = egui::Rect::from_min_size(
                                    egui::pos2(img_area.min.x + 6.0, img_area.max.y - 32.0),
                                    egui::vec2(10.0 + 5.0 * STEP, 26.0),
                                );
                                painter.rect_filled(row, 13.0, egui::Color32::from_black_alpha(190));
                                // Gold: the player's own rating. Blue: the community's,
                                // shown while the player has not rated the table.
                                let (rating, fill) = if table.user.rating_tenths > 0 {
                                    (table.user.rating_tenths as f32 / 10.0, STAR_GOLD)
                                } else if let Some(avg) = community {
                                    (avg, STAR_COMMUNITY)
                                } else {
                                    (0.0, STAR_GOLD)
                                };
                                for k in 0..5 {
                                    let c = egui::pos2(
                                        row.min.x + 5.0 + STEP / 2.0 + k as f32 * STEP,
                                        row.center().y,
                                    );
                                    paint_rating_star(
                                        &painter,
                                        c,
                                        9.5,
                                        (rating - k as f32).clamp(0.0, 1.0),
                                        fill,
                                    );
                                }
                                let rating_resp = ui.interact(
                                    row,
                                    ui.scope_id().with(("rating", idx)),
                                    sense,
                                );
                                if rating_resp.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                if rating_resp.clicked()
                                    && let Some(pos) = rating_resp.interact_pointer_pos()
                                {
                                    // Where in the row was the click: 0 to 5 stars, to a
                                    // tenth. Clicking the current value clears it.
                                    let stars = (pos.x - (row.min.x + 5.0)) / STEP;
                                    let tenths = (stars * 10.0).round().clamp(0.0, 50.0) as u8;
                                    let new = if tenths == table.user.rating_tenths {
                                        0
                                    } else {
                                        tenths
                                    };
                                    rate_set = Some((idx, new));
                                }
                            }

                            // Community rating from VPinPlay (top-left): a small
                            // star and the average, when the table has one.
                            if let Some(rating) =
                                table.vps_id.as_ref().and_then(|id| self.community.get(id))
                            {
                                let text = format!("{:.1}", rating.avg);
                                let pill = egui::Rect::from_min_size(
                                    egui::pos2(img_area.min.x + 6.0, img_area.min.y + 6.0),
                                    egui::vec2(58.0, 24.0),
                                );
                                painter.rect_filled(pill, 12.0, egui::Color32::from_black_alpha(190));
                                paint_star(
                                    &painter,
                                    egui::pos2(pill.min.x + 14.0, pill.center().y),
                                    8.5,
                                    STAR_COMMUNITY,
                                );
                                painter.text(
                                    egui::pos2(pill.min.x + 26.0, pill.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    text,
                                    egui::FontId::new(15.0, egui::FontFamily::Proportional),
                                    egui::Color32::WHITE,
                                );
                            }

                            // Reported problems: a "!" disk in the top-right
                            // corner, left of the update badge when there is
                            // one. A click opens the list.
                            if !table.user.problems.is_empty() {
                                let r = 14.0;
                                let shift = if table.update_available {
                                    2.0 * r + 6.0
                                } else {
                                    0.0
                                };
                                let center = egui::pos2(
                                    img_area.max.x - r - 4.0 - shift,
                                    img_area.min.y + r + 4.0,
                                );
                                super::problems::paint_mark(&painter, center, r);
                                let what: Vec<String> = table
                                    .user
                                    .problems
                                    .iter()
                                    .map(|p| t!(p.label_key()).to_string())
                                    .collect();
                                let resp = ui
                                    .interact(
                                        egui::Rect::from_center_size(
                                            center,
                                            egui::vec2(r * 2.0, r * 2.0),
                                        ),
                                        ui.scope_id().with(("problem_badge", idx)),
                                        sense,
                                    )
                                    .on_hover_text(what.join("\n"));
                                if resp.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                if resp.clicked() {
                                    problem_open = Some(idx);
                                }
                            }

                            // Update-available badge: small "↑" disk in the
                            // top-right corner of the image area. Set by the
                            // scan and the catalog refresh when a newer version
                            // of this very table is on VPS (`vpsdb::update_check`).
                            // Click → open the VPS catalog page for this game
                            // in the user's browser; allocated AFTER the card
                            // so egui's hit-testing routes the click here
                            // instead of triggering the card's launch handler.
                            if table.update_available {
                                let badge_radius = 14.0;
                                let badge_center = egui::pos2(
                                    img_area.max.x - badge_radius - 4.0,
                                    img_area.min.y + badge_radius + 4.0,
                                );
                                let badge_rect = egui::Rect::from_center_size(
                                    badge_center,
                                    egui::vec2(badge_radius * 2.0, badge_radius * 2.0),
                                );
                                let badge_resp = ui.interact(
                                    badge_rect,
                                    ui.scope_id().with(("update_badge", idx)),
                                    sense,
                                );
                                let bg_color = if badge_resp.hovered() {
                                    p.tint(p.info, 200)
                                } else {
                                    p.info
                                };
                                painter.circle_filled(badge_center, badge_radius, bg_color);
                                painter.circle_stroke(
                                    badge_center,
                                    badge_radius,
                                    egui::Stroke::new(1.5, egui::Color32::from_rgb(20, 80, 140)),
                                );
                                painter.text(
                                    badge_center,
                                    egui::Align2::CENTER_CENTER,
                                    "↑",
                                    egui::FontId::new(20.0, egui::FontFamily::Proportional),
                                    egui::Color32::WHITE,
                                );
                                if badge_resp.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                // Tooltip on hover — replaces the previous
                                // bare circle with a friendly hint that
                                // explains what clicking does. The egui
                                // tooltip uses the response's hover state
                                // and renders a small floating panel near
                                // the cursor.
                                let badge_resp =
                                    badge_resp.on_hover_text(t!("launcher_update_badge_tooltip"));
                                if badge_resp.clicked()
                                    && let Some(ref vid) = table.vps_id
                                {
                                    let url = format!(
                                        "https://virtualpinballspreadsheet.github.io/games?game={vid}"
                                    );
                                    log::info!("Opening VPS page: {url}");
                                    ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                                }
                            }
                        }
                    });
                    ui.add_space(4.0);
                }
            });
        }

        // Which pictures to hold: the page on screen (plus the selection, if
        // it was jumped to) in the GPU at full size, the page before and the
        // page after in RAM.
        {
            let on_screen: Vec<usize> = {
                let mut v: Vec<usize> = visible_pos.iter().map(|&fi| filtered[fi]).collect();
                if let Some(sel) = self
                    .tables
                    .get(self.selected_table)
                    .map(|_| self.selected_table)
                    && !v.contains(&sel)
                {
                    v.push(sel);
                }
                v
            };
            let near = near_pages(&visible_pos, &filtered);
            let tables_dir = self.tables_dir.clone();
            let paths: Vec<std::path::PathBuf> =
                self.tables.iter().map(|t| t.path.clone()).collect();
            let rel = move |idx: usize| -> Option<String> {
                paths
                    .get(idx)?
                    .strip_prefix(&tables_dir)
                    .ok()
                    .map(|p| p.to_string_lossy().into_owned())
            };
            self.bg_cache.update(ui.ctx(), &on_screen, &near, &rel);
            self.wheels.update(ui.ctx());
            self.backglasses.update(ui.ctx());
            self.playfields.update(ui.ctx());
            self.dmds.update(ui.ctx());
        }

        if let Some(idx) = fav_toggle {
            self.selected_table = idx;
            self.toggle_favorite_selected();
            self.scroll_to_selected = false;
        }
        if let Some(idx) = problem_open {
            self.selected_table = idx;
            self.open_problem_dialog();
        }
        if let Some((idx, rating)) = rate_set {
            self.selected_table = idx;
            self.rate_selected(rating);
            self.scroll_to_selected = false;
        }
        if let Some(idx) = launch_idx {
            self.selected_table = idx;
            let path = self.tables[idx].path.clone();
            let ctx = ui.ctx().clone();
            self.begin_table_launch(path, &ctx);
        }

        // Covers stay down while the crash report is up. They are documented
        // right below as taking the pointer focus when the cursor grazes their
        // screen — which strands the arrow on the backglass. Bringing them back
        // at the exact moment the user has to click Copy or Save is how a
        // report ends up unreachable, which is what a field report described.
        if self.vpx_error_log.is_none() {
            if self.vpx_hide_covers {
                // A table is playing: its own windows are on top. Where it
                // draws nothing the screen stays black instead of showing the
                // desktop.
                self.render_black_covers(ui);
            } else {
                self.render_cover_viewports(ui);
            }
        }
    }

    /// While a table plays: a black window on each screen the launcher covers,
    /// below Visual Pinball's windows, so that a screen the table does not use
    /// is black rather than the desktop.
    fn render_black_covers(&self, ui: &mut egui::Ui) {
        if std::env::var("PINREADY_NO_COVERS").is_ok() {
            return;
        }
        for (role, id, title) in [
            (DisplayRole::Backglass, BG_VIEWPORT, "PinReady — Backglass"),
            (DisplayRole::Dmd, DMD_VIEWPORT, "PinReady — DMD"),
            (DisplayRole::Topper, TOPPER_VIEWPORT, "PinReady — Topper"),
        ] {
            if let Some(idx) = self
                .displays
                .iter()
                .find(|d| d.role == role)
                .map(|d| d.monitor_index)
            {
                Self::show_logo_viewport(ui, id, title, idx, true, CoverContent::default());
            }
        }
    }

    /// Backglass image on BG, VPX logo cover on DMD and Topper.
    /// Uses `with_monitor(idx)` to place each viewport — same mechanism as the
    /// main PF viewport. Monitor index = position in `self.displays`.
    /// Report, once per focus change, whether a cover viewport is the one
    /// holding the keyboard focus. Only a viewport can tell for itself, so
    /// the answer has to come from inside its own render closure.
    fn diag_cover_focus(ctx: &egui::Context, name: &str) {
        if std::env::var("PINREADY_CURSOR_DIAG").is_err() {
            return;
        }
        let focused = ctx.input(|i| i.viewport().focused).unwrap_or(false);
        let id = egui::Id::unique(("cover_focus_diag", name));
        let previous = ctx.data(|d| d.get_temp::<bool>(id));
        if previous != Some(focused) {
            ctx.data_mut(|d| d.insert_temp(id, focused));
            log::info!("cover {name}: focused={focused}");
        }
    }

    /// Log, once per change, what the backglass cover is painting. Written
    /// from inside the cover's own pass: when the screen stays blank or stuck
    /// while these lines follow the selection, the cover is being drawn and
    /// the picture is lost on its way to the screen; when they stop, the
    /// cover itself is no longer being run.
    fn log_backglass_cover(ctx: &egui::Context, uri: &str, table: &str, has_image: bool) {
        let id = egui::Id::unique("backglass_cover_painted");
        let current = (uri.to_owned(), has_image);
        let previous = ctx.data(|d| d.get_temp::<(String, bool)>(id));
        if previous.as_ref() != Some(&current) {
            log::info!(
                "Backglass cover: painting {table} ({})",
                if has_image {
                    uri
                } else {
                    "no image yet, showing its name"
                }
            );
            ctx.data_mut(|d| d.insert_temp(id, current));
        }
    }

    /// What the table says about itself, centred on the cover: its name large,
    /// then maker and year, then one fact per line. Coloured letters with a
    /// black outline, so that it reads on any picture; a line wider than the
    /// cover is made smaller to fit.
    fn paint_cover_info(
        ui: &egui::Ui,
        info: &crate::table_info::TableInfo,
        extra: &[(String, egui::Color32)],
        hints: &[String],
    ) {
        use egui::{Color32, FontId, Pos2};
        let rect = ui.max_rect();
        let width = rect.width();
        let base = (width * 0.04).clamp(14.0, 64.0);
        let mut lines: Vec<(&str, f32, Color32)> = vec![(
            info.title.as_str(),
            base * 1.7,
            Color32::from_rgb(255, 214, 64),
        )];
        if !info.subtitle.is_empty() {
            lines.push((
                info.subtitle.as_str(),
                base * 1.1,
                Color32::from_rgb(255, 150, 70),
            ));
        }
        for l in &info.lines {
            lines.push((l.as_str(), base * 0.9, Color32::from_rgb(130, 230, 255)));
        }
        // favourite and ratings, in the colours of the grid
        for (text, color) in extra {
            lines.push((text.as_str(), base * 1.0, *color));
        }
        // a word about what is missing and how to fill it, small and pale
        for hint in hints {
            lines.push((hint.as_str(), base * 0.8, Color32::from_rgb(200, 200, 210)));
        }
        let painter = ui.painter();
        let max_w = width * 0.9;
        // Each line laid out once to know its size, smaller when too wide
        let laid: Vec<(f32, Color32, std::sync::Arc<egui::Galley>)> = lines
            .iter()
            .map(|(text, size, color)| {
                let mut size = *size;
                let mut g =
                    painter.layout_no_wrap((*text).to_string(), FontId::proportional(size), *color);
                if g.size().x > max_w {
                    size *= max_w / g.size().x;
                    g = painter.layout_no_wrap(
                        (*text).to_string(),
                        FontId::proportional(size),
                        *color,
                    );
                }
                (size, *color, g)
            })
            .collect();
        let gap = base * 0.35;
        let total: f32 = laid.iter().map(|(_, _, g)| g.size().y).sum::<f32>()
            + gap * laid.len().saturating_sub(1) as f32;
        let mut y = rect.center().y - total / 2.0;
        for ((size, color, galley), (text, _, _)) in laid.iter().zip(lines.iter()) {
            let x = rect.center().x - galley.size().x / 2.0;
            let outline = (size * 0.07).clamp(1.5, 5.0);
            let black = painter.layout_no_wrap(
                (*text).to_string(),
                FontId::proportional(*size),
                Color32::BLACK,
            );
            for (dx, dy) in [
                (-1.0, -1.0),
                (0.0, -1.0),
                (1.0, -1.0),
                (-1.0, 0.0),
                (1.0, 0.0),
                (-1.0, 1.0),
                (0.0, 1.0),
                (1.0, 1.0),
            ] {
                painter.galley(
                    Pos2::new(x + dx * outline, y + dy * outline),
                    black.clone(),
                    Color32::BLACK,
                );
            }
            // drawn twice, a hair apart, for a heavier stroke
            painter.galley(Pos2::new(x, y), galley.clone(), *color);
            painter.galley(Pos2::new(x + 0.8, y), galley.clone(), *color);
            y += galley.size().y + gap;
        }
    }

    /// Body of the backglass cover: the selected table's picture, with what the
    /// table says about itself over it, or its name while the picture is not
    /// there yet.
    fn paint_backglass_cover(
        ui: &mut egui::Ui,
        uri: &str,
        table_name: &str,
        bg: Option<&egui::TextureHandle>,
        info: Option<(&crate::table_info::TableInfo, &[(String, egui::Color32)])>,
    ) {
        let ctx = ui.ctx().clone();
        Self::diag_cover_focus(&ctx, "backglass");
        Self::log_backglass_cover(&ctx, uri, table_name, bg.is_some());
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(egui::Color32::BLACK))
            .show(ui, |ui| {
                if let Some(tex) = bg {
                    ui.centered_and_justified(|ui| {
                        ui.add(
                            egui::Image::from_texture(egui::load::SizedTexture::new(
                                tex.id(),
                                tex.resolution_vec2(),
                            ))
                            .shrink_to_fit(),
                        );
                    });
                } else if info.is_none() {
                    ui.centered_and_justified(|ui| {
                        ui.colored_label(
                            egui::Color32::WHITE,
                            egui::RichText::new(table_name).size(32.0),
                        );
                    });
                }
                // Only on the black ground: never over the game's own picture
                if bg.is_none()
                    && let Some((info, extra)) = info
                {
                    // no picture here: say so, and how a picture can be added
                    let hints = [
                        t!("info_no_backglass").to_string(),
                        t!("launcher_missing_hint_launcher").to_string(),
                    ];
                    Self::paint_cover_info(ui, info, extra, &hints);
                }
            });
    }

    fn render_cover_viewports(&self, ui: &mut egui::Ui) {
        // Diagnostic escape hatch: the playfield never gets focus in cabinet
        // mode, and the covers are the prime suspect — they map after it, and
        // Mutter is known to ignore their `with_active(false)` (which is why
        // egui-keyfunnel exists at all). Running without them says whether
        // they are the ones holding the focus.
        if std::env::var("PINREADY_NO_COVERS").is_ok() {
            return;
        }

        // Backglass image
        if let Some(bg_idx) = self
            .displays
            .iter()
            .find(|d| d.role == DisplayRole::Backglass)
            .map(|d| d.monitor_index)
            && !self.tables.is_empty()
        {
            let selected = self.selected_table.min(self.tables.len() - 1);
            let table_name = self.tables[selected].name.clone();
            // The full picture if the page's pictures are in the GPU, else
            // its thumbnail, else nothing yet (the cover shows the name).
            let bg_tex = self
                .video_bg
                .as_ref()
                .and_then(|v| v.texture().cloned())
                .or_else(|| self.bg_screen_texture(selected));
            let info = self.selected_cover_info();
            let extra = self.cover_extra();
            let uri = format!("table {}/{selected}", self.scan_generation);

            let bg_viewport_id = egui::ViewportId::from_hash_of(BG_VIEWPORT);
            let builder = egui::ViewportBuilder::default()
                .with_title("PinReady — Backglass")
                .with_decorations(false)
                .with_monitor(bg_idx)
                .with_active(false)
                // A cover is a picture, never a target. Left
                // clickable, Mutter hands it the pointer focus when
                // the cursor grazes the backglass screen, which drops
                // the playfield's pointer constraint: the arrow
                // escapes onto the backglass and freezes there,
                // because the moves it needs are now being delivered
                // to this window.
                .with_mouse_passthrough(COVER_MOUSE_PASSTHROUGH);
            if BACKGLASS_COVER_IMMEDIATE {
                ui.ctx()
                    .show_viewport_immediate(bg_viewport_id, builder, move |ui, _class| {
                        Self::paint_backglass_cover(
                            ui,
                            &uri,
                            &table_name,
                            bg_tex.as_ref(),
                            info.as_deref().map(|i| (i, extra.as_slice())),
                        );
                    });
            } else {
                ui.ctx().request_repaint_of(bg_viewport_id);
                ui.ctx()
                    .show_viewport_deferred(bg_viewport_id, builder, move |ui, _class| {
                        Self::paint_backglass_cover(
                            ui,
                            &uri,
                            &table_name,
                            bg_tex.as_ref(),
                            info.as_deref().map(|i| (i, extra.as_slice())),
                        );
                    });
            }
        }

        // DMD cover
        if let Some(dmd_idx) = self
            .displays
            .iter()
            .find(|d| d.role == DisplayRole::Dmd)
            .map(|d| d.monitor_index)
        {
            Self::show_logo_viewport(
                ui,
                DMD_VIEWPORT,
                "PinReady — DMD",
                dmd_idx,
                false,
                CoverContent {
                    info: self.selected_cover_info(),
                    extra: self.cover_extra(),
                    video: self.video_dmd.as_ref().and_then(|v| v.texture().cloned()),
                },
            );
        }

        // Topper cover
        if let Some(tp_idx) = self
            .displays
            .iter()
            .find(|d| d.role == DisplayRole::Topper)
            .map(|d| d.monitor_index)
        {
            // While a table plays the topper is black: nothing but a PUP pack
            // draws there (above this cover), and without one the desktop or a
            // grey logo would show
            let playing = self.vpx_running.load(std::sync::atomic::Ordering::Relaxed);
            Self::show_logo_viewport(
                ui,
                TOPPER_VIEWPORT,
                "PinReady — Topper",
                tp_idx,
                playing,
                CoverContent {
                    info: self.selected_cover_info(),
                    extra: self.cover_extra(),
                    video: None,
                },
            );
        }
    }

    /// Show a viewport with the VPX logo on a grey background (plain black
    /// when `black`), placed borderless fullscreen on the given monitor index.
    fn show_logo_viewport(
        ui: &mut egui::Ui,
        id: &'static str,
        title: &str,
        monitor_idx: usize,
        black: bool,
        content: CoverContent,
    ) {
        let CoverContent { info, extra, video } = content;
        let viewport_id = egui::ViewportId::from_hash_of(id);
        // The window repaints only when asked: without this it keeps the facts
        // of the table that was selected when it last drew. A black cover (a
        // table is playing) is asked once, when it turns black: repainting it
        // with every frame brings the launcher's window above Visual Pinball's.
        let key = egui::Id::unique("cover_black").with(id);
        let was: Option<bool> = ui.ctx().data(|d| d.get_temp(key));
        if !black || was != Some(black) {
            ui.ctx().request_repaint_of(viewport_id);
        }
        ui.ctx().data_mut(|d| d.insert_temp(key, black));
        ui.ctx().show_viewport_deferred(
            viewport_id,
            egui::ViewportBuilder::default()
                .with_title(title)
                .with_decorations(false)
                .with_monitor(monitor_idx)
                .with_active(false)
                // See the backglass cover: covers must not attract the pointer.
                .with_mouse_passthrough(COVER_MOUSE_PASSTHROUGH),
            move |ui, _class| {
                let ctx = ui.ctx().clone();
                Self::diag_cover_focus(&ctx, id);
                egui_extras::install_image_loaders(&ctx);
                ctx.include_bytes("bytes://vpx_logo", VPX_LOGO);
                let fill = if black {
                    egui::Color32::BLACK
                } else {
                    egui::Color32::from_rgb(80, 80, 85)
                };
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE.fill(fill))
                    .show(ui, |ui| {
                        if black {
                            return;
                        }
                        if let Some(tex) = &video {
                            // the table's DMD clip, on a black ground
                            ui.painter()
                                .rect_filled(ui.max_rect(), 0.0, egui::Color32::BLACK);
                            ui.centered_and_justified(|ui| {
                                ui.add(
                                    egui::Image::from_texture(egui::load::SizedTexture::new(
                                        tex.id(),
                                        tex.resolution_vec2(),
                                    ))
                                    .shrink_to_fit(),
                                );
                            });
                            return;
                        }
                        if let Some(info) = &info {
                            // the table's own facts take the place of the logo
                            Self::paint_cover_info(ui, info, &extra, &[]);
                            return;
                        }
                        ui.centered_and_justified(|ui| {
                            let img = egui::Image::new("bytes://vpx_logo")
                                .max_size(egui::vec2(512.0, 512.0))
                                .tint(egui::Color32::from_rgba_premultiplied(180, 180, 190, 200));
                            ui.add(img);
                        });
                    });
            },
        );
    }

    /// Render one full-width banner per pending update (VPX + PinReady).
    /// Each banner shows either a clickable "available" button, a live
    /// progress bar during download, or an error label. Text is centered
    /// (ProgressBar centers by default; the button spans full width via
    /// `add_sized`). Rendering here — below the header, not inside it —
    /// keeps the button row height stable across state transitions.
    fn render_update_banners(&mut self, ui: &mut egui::Ui, mn: &mut super::mnemonic::Mnemonics) {
        let has_vpx = self.update_downloading
            || self.vpx_latest_release.is_some()
            || self.update_error.is_some();
        let has_pinready = self.pinready_updating
            || self.pinready_latest_release.is_some()
            || self.pinready_update_error.is_some();
        // Head tracking decides for itself further down — it has to poll its
        // worker and its version check first, and both can turn the bar on.
        let has_ht = self.ht_banner_wanted();
        // Tiles being (re)built: the pictures come in table by table
        let tiles_total = self.tables.len();
        let tiles_done = self.tables.iter().filter(|t| t.has_bg).count();
        let clearing = self.rebuild_clear_rx.is_some();
        let has_tiles = clearing || (self.bg_rx.is_some() && tiles_done < tiles_total);
        if !has_vpx && !has_pinready && !has_ht && !has_tiles {
            return;
        }

        // Same 2%-of-height sizing rule as the header — banners keep
        // parity with the buttons above them across desktop/4K PF.
        let text_size = (ui.available_height() * 0.02).ceil().max(12.0);
        let bar_h = (text_size * 1.8).ceil();
        let full_w = ui.available_width();

        let render_error = |ui: &mut egui::Ui, msg: String| {
            ui.add_sized(
                [full_w, bar_h],
                egui::Label::new(
                    egui::RichText::new(msg)
                        .size(text_size)
                        .color(theme::pal(ui.ctx()).error),
                ),
            );
        };

        if has_tiles {
            let (fraction, text) = if clearing {
                (0.0, t!("tiles_clearing").to_string())
            } else {
                (
                    tiles_done as f32 / tiles_total.max(1) as f32,
                    t!("tiles_progress", done = tiles_done, total = tiles_total).to_string(),
                )
            };
            let mut bar = egui::ProgressBar::new(fraction)
                .desired_width(full_w)
                .desired_height(bar_h)
                .text(egui::RichText::new(text).size(text_size).strong());
            if clearing {
                bar = bar.animate(true);
            }
            ui.add(bar);
            // The bar moves without any input: keep repainting while it is up
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(250));
        }

        if has_vpx {
            if self.update_downloading {
                let (current, total) = self.update_progress;
                let (progress, txt) = if total > 0 {
                    let pct = (current as f32 / total as f32 * 100.0) as u32;
                    let mb = current / (1024 * 1024);
                    let total_mb = total / (1024 * 1024);
                    (
                        current as f32 / total as f32,
                        t!("update_progress", mb = mb, total = total_mb, pct = pct).to_string(),
                    )
                } else {
                    (0.0, t!("update_extracting").to_string())
                };
                ui.add(
                    egui::ProgressBar::new(progress)
                        .desired_width(full_w)
                        .desired_height(bar_h)
                        .text(egui::RichText::new(txt).size(text_size).strong()),
                );
            } else if let Some(release) = self.vpx_latest_release.clone() {
                let label = t!("update_button", tag = release.tag.as_str()).to_string();
                let m = mn.pick(&label, "Update VPX");
                let color = theme::pal(ui.ctx()).success;
                let btn = ui.add_sized(
                    [full_w, bar_h],
                    egui::Button::new(m.widget_text(ui, color, Some(text_size))),
                );
                let btn = m.tooltip(btn);
                if btn.clicked() || mn.hit(&m) {
                    self.start_vpx_download(&release);
                }
            }
            if let Some(err) = self.update_error.clone() {
                render_error(ui, t!("update_error", msg = err.as_str()).to_string());
            }
        }

        if has_vpx && has_pinready {
            ui.add_space(4.0);
        }

        if has_pinready {
            if self.pinready_updating {
                let (current, total) = self.pinready_update_progress;
                let (progress, txt) = if total > 0 {
                    let pct = (current as f32 / total as f32 * 100.0) as u32;
                    let mb = current / (1024 * 1024);
                    let total_mb = total / (1024 * 1024);
                    (
                        current as f32 / total as f32,
                        t!(
                            "pinready_update_progress",
                            mb = mb,
                            total = total_mb,
                            pct = pct
                        )
                        .to_string(),
                    )
                } else {
                    (0.0, t!("pinready_update_extracting").to_string())
                };
                ui.add(
                    egui::ProgressBar::new(progress)
                        .desired_width(full_w)
                        .desired_height(bar_h)
                        .text(egui::RichText::new(txt).size(text_size).strong()),
                );
            } else if let Some(release) = self.pinready_latest_release.clone() {
                let label = t!("pinready_update_button", tag = release.tag.as_str()).to_string();
                let m = mn.pick(&label, "Update PinReady");
                let color = theme::pal(ui.ctx()).info;
                let btn = ui.add_sized(
                    [full_w, bar_h],
                    egui::Button::new(m.widget_text(ui, color, Some(text_size))),
                );
                let btn = m.tooltip(btn);
                if btn.clicked() || mn.hit(&m) {
                    self.start_pinready_download(&release);
                }
            }
            if let Some(err) = self.pinready_update_error.clone() {
                render_error(
                    ui,
                    t!("pinready_update_error", msg = err.as_str()).to_string(),
                );
            }
        }

        if has_ht {
            if has_vpx || has_pinready {
                ui.add_space(4.0);
            }
            self.render_ht_banner(ui, mn, text_size, bar_h, full_w);
        }

        ui.add_space(4.0);
    }

    /// Is there anything to say about head tracking right now?
    ///
    /// Only for someone who actually runs it: the plugin has to be installed
    /// **and** enabled. Offering an update for something you don't use is
    /// noise, and the launcher bar is prime real estate on a cabinet.
    ///
    /// Also where the version check is kicked off — lazily, once, and only
    /// under those same conditions, so a desktop user without the plugin never
    /// makes the network call.
    fn ht_banner_wanted(&mut self) -> bool {
        use crate::headtracking_install as ht;
        if ht::platform_asset_suffix().is_none() {
            return false;
        }
        let install_dir = std::path::PathBuf::from(&self.vpx_install_dir);
        let installed = self
            .ht_installed_version
            .get_or_insert_with(|| ht::installed_version(&install_dir))
            .clone();
        if installed.is_none() {
            return false;
        }
        // Absent key = on, matching what the wizard defaults a freshly
        // installed plugin to.
        if self.config.get_i32("Plugin.HeadTracking", "Enable") == Some(0) {
            return false;
        }

        // Drain the installer worker.
        let mut finished = false;
        if let Some(rx) = &self.ht_install_rx {
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    ht::HtEvent::Status(key) => self.ht_status_key = Some(key),
                    ht::HtEvent::Done { tag } => {
                        self.ht_done_tag = Some(tag);
                        self.ht_installed_version = None; // re-read from disk
                        self.ht_latest_version = None;
                        finished = true;
                    }
                    ht::HtEvent::Error(msg) => {
                        self.ht_error = Some(msg);
                        finished = true;
                    }
                }
            }
        }
        if finished {
            self.ht_install_rx = None;
            self.ht_status_key = None;
        }

        // Ask GitHub once what the button would install.
        if self.ht_latest_rx.is_none() && self.ht_latest_version.is_none() {
            self.ht_latest_rx = Some(ht::spawn_latest_version());
        }
        if let Some(rx) = &self.ht_latest_rx
            && let Ok(version) = rx.try_recv()
        {
            self.ht_latest_version = Some(version);
            self.ht_latest_rx = None;
        }

        let update_available = match (&installed, &self.ht_latest_version) {
            (Some(from), Some(Some(to))) => from != to,
            _ => false,
        };
        update_available
            || self.ht_install_rx.is_some()
            || self.ht_done_tag.is_some()
            || self.ht_error.is_some()
    }

    /// The head-tracking bar itself. No byte progress here: the installer
    /// reports named steps, not a download size, so the running state is a
    /// label rather than a progress bar that would have to lie.
    fn render_ht_banner(
        &mut self,
        ui: &mut egui::Ui,
        mn: &mut super::mnemonic::Mnemonics,
        text_size: f32,
        bar_h: f32,
        full_w: f32,
    ) {
        use crate::headtracking_install as ht;
        if self.ht_install_rx.is_some() {
            let txt = self.ht_status_key.map_or_else(
                || t!("ht_status_installing").to_string(),
                |k| t!(k).to_string(),
            );
            ui.add_sized(
                [full_w, bar_h],
                egui::Label::new(egui::RichText::new(txt).size(text_size).strong()),
            );
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(300));
        } else {
            let installed = self.ht_installed_version.clone().flatten();
            let latest = self.ht_latest_version.clone().flatten();
            if let (Some(from), Some(to)) = (installed, latest)
                && from != to
            {
                let label = t!(
                    "ht_update_button_to",
                    from = from.as_str(),
                    to = to.as_str()
                )
                .to_string();
                let m = mn.pick(&label, "Update head tracking");
                let color = theme::pal(ui.ctx()).warning;
                let btn = ui.add_sized(
                    [full_w, bar_h],
                    egui::Button::new(m.widget_text(ui, color, Some(text_size))),
                );
                let btn = m.tooltip(btn);
                if btn.clicked() || mn.hit(&m) {
                    self.ht_error = None;
                    self.ht_done_tag = None;
                    let dir = std::path::PathBuf::from(&self.vpx_install_dir);
                    self.ht_install_rx = Some(ht::spawn_install(dir));
                }
            }
        }
        if let Some(tag) = self.ht_done_tag.clone() {
            ui.add_sized(
                [full_w, bar_h],
                egui::Label::new(
                    egui::RichText::new(t!("ht_banner_done", tag = tag.as_str()).to_string())
                        .size(text_size)
                        .color(theme::pal(ui.ctx()).success),
                ),
            );
        }
        if let Some(err) = self.ht_error.clone() {
            ui.add_sized(
                [full_w, bar_h],
                egui::Label::new(
                    egui::RichText::new(format!("⚠ {err}"))
                        .size(text_size)
                        .color(theme::pal(ui.ctx()).error),
                ),
            );
        }
    }
}

/// Build a `LayoutJob` from a multi-line log, painting common
/// crash/error vocabulary in red so the user can spot the meaningful
/// lines at a glance. Case-insensitive matching, longest-keyword-wins
/// to avoid double-coloring "segmentation" then "fault" separately.
fn highlight_error_keywords(text: &str, style: &egui::Style) -> egui::text::LayoutJob {
    use egui::text::{LayoutJob, TextFormat};
    // Sorted longest-first so e.g. "segmentation fault" wins over "fault".
    const KEYWORDS: &[&str] = &[
        "segmentation fault",
        "stack overflow",
        "buffer overrun",
        "heap corruption",
        "core dumped",
        "core dump",
        "access violation",
        "killed by",
        "panicked",
        "panic",
        "exception",
        "assertion",
        "assert",
        "segfault",
        "coredump",
        "aborted",
        "abort",
        "crashed",
        "crash",
        "failed",
        "failure",
        "fatal",
        "errors",
        "errored",
        "error",
        "warning",
        "warn",
    ];
    let font = egui::FontId::monospace(style.text_styles[&egui::TextStyle::Monospace].size);
    let normal = TextFormat {
        font_id: font.clone(),
        color: style.visuals.text_color(),
        ..Default::default()
    };
    let highlight = TextFormat {
        font_id: font,
        color: egui::Color32::from_rgb(255, 110, 110),
        ..Default::default()
    };

    let mut job = LayoutJob::default();
    let lower = text.to_ascii_lowercase();
    let bytes = text.as_bytes();
    let mut i = 0;
    // Compare in byte-space: all keywords are pure ASCII so byte-level
    // `eq_ignore_ascii_case` is correct, and unlike `&str[i..j]` slicing
    // it does NOT panic when `j` falls inside a multibyte UTF-8 char
    // (the `·` separators in the system header are 2-byte chars and
    // triggered exactly that panic on non-ASCII content). We only
    // re-enter `&str` when we know both ends are valid char boundaries —
    // in `job.append(&text[start..end], …)`, where `start`/`end` are
    // either 0, `text.len()`, a position we walked to via
    // `chars().next().len_utf8()`, or `i + kw.len()` (kw is ASCII =
    // ends on a char boundary because we scan from a char boundary).
    let lower_bytes = lower.as_bytes();
    while i < text.len() {
        // Try to match a keyword at this byte offset.
        let mut matched: Option<usize> = None;
        for kw in KEYWORDS {
            let kw_bytes = kw.as_bytes();
            let end = i + kw_bytes.len();
            if end <= lower_bytes.len() && lower_bytes[i..end].eq_ignore_ascii_case(kw_bytes) {
                // Word-ish boundary: don't highlight inside another word
                // (so "panicked" doesn't paint on "panickedness", and
                // "warn" stops short of "warning" handling above since
                // we sort longest-first).
                let before_ok = i == 0 || !is_word_char(bytes[i - 1]);
                let after_ok = end == bytes.len() || !is_word_char(bytes[end]);
                if before_ok && after_ok {
                    matched = Some(kw_bytes.len());
                    break;
                }
            }
        }
        if let Some(len) = matched {
            job.append(&text[i..i + len], 0.0, highlight.clone());
            i += len;
        } else {
            // Walk forward one char (UTF-8 safe) into the normal segment,
            // batched until we hit the next keyword start.
            let start = i;
            let next_char_len = text[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
            i += next_char_len;
            // Greedy fast-path: extend as long as no keyword starts here.
            'extend: while i < text.len() {
                for kw in KEYWORDS {
                    let kw_bytes = kw.as_bytes();
                    let end = i + kw_bytes.len();
                    if end <= lower_bytes.len()
                        && lower_bytes[i..end].eq_ignore_ascii_case(kw_bytes)
                    {
                        let before_ok = !is_word_char(bytes[i - 1]);
                        let after_ok = end == bytes.len() || !is_word_char(bytes[end]);
                        if before_ok && after_ok {
                            break 'extend;
                        }
                    }
                }
                let step = text[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
                i += step;
            }
            job.append(&text[start..i], 0.0, normal.clone());
        }
    }
    job
}

fn is_word_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Write the error report where the user chooses. Returns the path written, or
/// why it could not be — never a silent success: on a cabinet the file has to
/// be findable again, and "it saved somewhere" is not findable.
///
/// `None` when the picker is cancelled, which is a normal answer and leaves the
/// previous feedback line alone.
fn save_error_log(log: &str) -> Option<Result<String, String>> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    let path = rfd::FileDialog::new()
        .set_title(t!("launcher_error_save").to_string())
        .set_file_name(format!("pinready-vpx-error-{stamp}.log"))
        .save_file()?;
    Some(match std::fs::write(&path, log) {
        Ok(()) => {
            log::info!("VPX error report saved to {}", path.display());
            Ok(path.display().to_string())
        }
        Err(e) => {
            log::warn!(
                "could not save the VPX error report to {}: {e}",
                path.display()
            );
            Err(e.to_string())
        }
    })
}

pub(super) const STAR_GOLD: egui::Color32 = egui::Color32::from_rgb(255, 200, 40);
const STAR_BRIGHT: egui::Color32 = egui::Color32::from_rgb(255, 222, 70);
/// The community's rating, to tell it from the player's own (gold).
const STAR_COMMUNITY: egui::Color32 = egui::Color32::from_rgb(90, 175, 255);

/// The ten corners of a five-pointed star (outer, inner, outer...).
/// What a DMD / topper cover shows: the table's facts, extra lines, or its clip.
#[derive(Default)]
struct CoverContent {
    info: Option<std::sync::Arc<crate::table_info::TableInfo>>,
    extra: Vec<(String, egui::Color32)>,
    video: Option<egui::TextureHandle>,
}

/// The tables of the page before and the page after the cards on screen.
/// `visible` holds positions in `filtered`, in any order: the carousel lists
/// them back to front and wraps around the end of the list (the crash of
/// 0.28: the first and last entries were taken as the smallest and largest).
pub(super) fn near_pages(visible: &[usize], filtered: &[usize]) -> Vec<usize> {
    let n = filtered.len();
    let (Some(&first), Some(&last)) = (visible.iter().min(), visible.iter().max()) else {
        return Vec::new();
    };
    if last >= n {
        return Vec::new();
    }
    let page = last - first + 1;
    let mut near: Vec<usize> = filtered[first.saturating_sub(page)..first].to_vec();
    near.extend_from_slice(&filtered[last + 1..(last + 1 + page).min(n)]);
    near
}

fn star_points(center: egui::Pos2, radius: f32) -> Vec<egui::Pos2> {
    (0..10)
        .map(|k| {
            let angle = -std::f32::consts::FRAC_PI_2 + k as f32 * std::f32::consts::PI / 5.0;
            let r = if k % 2 == 0 { radius } else { radius * 0.45 };
            center + egui::vec2(angle.cos() * r, angle.sin() * r)
        })
        .collect()
}

/// A five-pointed star, drawn as a triangle fan (egui's convex polygons
/// do not cover a star).
fn paint_star(painter: &egui::Painter, center: egui::Pos2, radius: f32, color: egui::Color32) {
    use egui::epaint::{Vertex, WHITE_UV};
    let mut mesh = egui::Mesh::default();
    mesh.vertices.push(Vertex {
        pos: center,
        uv: WHITE_UV,
        color,
    });
    for pos in star_points(center, radius) {
        mesh.vertices.push(Vertex {
            pos,
            uv: WHITE_UV,
            color,
        });
    }
    for k in 0..10u32 {
        mesh.indices.extend([0, 1 + k, 1 + (k + 1) % 10]);
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// How much the selected table's name strip grows: its sizes are set for a
/// 1080-pixel window side, and grow with the window's smaller side so the
/// name reads from a metre away on a 4K cabinet playfield.
pub(super) fn caption_scale(rect: egui::Rect) -> f32 {
    (rect.width().min(rect.height()) / 1080.0).max(1.0) * 1.4
}

/// Height of the selected table's name strip at the bottom of a layout.
pub(super) fn caption_height(rect: egui::Rect) -> f32 {
    90.0 * caption_scale(rect)
}

/// Colours of the name strip (a layout that fades it passes faded ones).
pub(super) struct CaptionColors {
    pub name: egui::Color32,
    pub stars: egui::Color32,
    pub place: egui::Color32,
}

/// The selected table's name strip, shared by the 3D layouts: its name,
/// the player's rating in stars and its place in the list (`place` of `n`),
/// in the bottom `caption_height` of `rect`. A name wider than the window
/// is set smaller to fit.
pub(super) fn paint_caption(
    painter: &egui::Painter,
    rect: egui::Rect,
    table: &TableEntry,
    place: usize,
    n: usize,
    colors: &CaptionColors,
) {
    let s = caption_scale(rect);
    let y = rect.bottom() - caption_height(rect) + 24.0 * s;
    let mut size = 30.0 * s;
    let room = rect.width() - 32.0 * s;
    let width = painter
        .layout_no_wrap(
            table.name.clone(),
            egui::FontId::proportional(size),
            colors.name,
        )
        .size()
        .x;
    if width > room && width > 0.0 {
        size = (size * room / width).max(10.0);
    }
    painter.text(
        egui::pos2(rect.center().x, y),
        egui::Align2::CENTER_CENTER,
        &table.name,
        egui::FontId::proportional(size),
        colors.name,
    );
    let stars = table.user.rating_tenths as f32 / 10.0;
    let row = y + 34.0 * s;
    for k in 0..5 {
        let c = egui::pos2(rect.center().x + (k as f32 - 2.0) * 28.0 * s, row);
        paint_rating_star(
            painter,
            c,
            11.0 * s,
            (stars - k as f32).clamp(0.0, 1.0),
            colors.stars,
        );
    }
    // right of the stars, what is wrong with it (the left corner belongs to
    // the on-screen keyboard's chip)
    super::problems::paint_caption_problem(
        painter,
        egui::Rect::from_min_max(
            egui::pos2(rect.center().x + 86.0 * s, row - 12.0 * s),
            egui::pos2(rect.right() - 110.0 * s, row + 12.0 * s),
        ),
        &table.user.problems,
        16.0 * s,
        colors.place,
    );
    painter.text(
        egui::pos2(rect.right() - 16.0 * s, row),
        egui::Align2::RIGHT_CENTER,
        format!("{place} / {n}"),
        egui::FontId::monospace(16.0 * s),
        colors.place,
    );
}

/// A rating star: black, outlined so it shows on a dark ground, with the
/// left `fraction` (0 to 1) of its width filled in gold.
pub(super) fn paint_rating_star(
    painter: &egui::Painter,
    center: egui::Pos2,
    radius: f32,
    fraction: f32,
    fill: egui::Color32,
) {
    paint_star(painter, center, radius, egui::Color32::BLACK);
    painter.add(egui::Shape::closed_line(
        star_points(center, radius),
        egui::Stroke::new(1.0, egui::Color32::from_gray(150)),
    ));
    if fraction > 0.0 {
        let clip = egui::Rect::from_min_max(
            egui::pos2(center.x - radius - 1.0, center.y - radius - 1.0),
            egui::pos2(
                center.x - radius
                    + 2.0 * radius * fraction.min(1.0)
                    + if fraction >= 1.0 { 1.0 } else { 0.0 },
                center.y + radius + 1.0,
            ),
        );
        paint_star(&painter.with_clip_rect(clip), center, radius, fill);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Regression: the system header contains middle-dot `·` (2 bytes
    /// in UTF-8). The previous implementation sliced `&str` directly
    /// and panicked when a keyword's byte window happened to end inside
    /// a `·`. The byte-space comparison fixes it; this test pins the
    /// behaviour so we don't regress.
    #[test]
    fn near_pages_takes_any_order_and_the_carousel_wrap() {
        let filtered: Vec<usize> = (100..120).collect();
        // grid: one page of 4 in order
        assert_eq!(
            near_pages(&[8, 9, 10, 11], &filtered),
            [104, 105, 106, 107, 112, 113, 114, 115]
        );
        // carousel: back to front, wrapping past the end (the crash)
        let near = near_pages(&[18, 2, 19, 1, 0], &filtered);
        assert!(near.iter().all(|i| filtered.contains(i)));
        // carousel, no wrap, back to front
        assert_eq!(
            near_pages(&[7, 3, 6, 4, 5], &filtered),
            [100, 101, 102, 108, 109, 110, 111, 112]
        );
        assert!(near_pages(&[], &filtered).is_empty());
        assert!(near_pages(&[25], &filtered).is_empty());
    }

    #[test]
    fn highlight_does_not_panic_on_multibyte_separators() {
        let style = egui::Style::default();
        let text = "$ /home/nico/visual_pinball/vpinballx_bgfx -play /home/nico/tables/avatar/avatar.vpx\n  cwd:    /home/nico\n  system: ubuntu 24.04.4 lts · x11 · gnome (mutter)\n  client: pinready v0.12.1\n\nvisual pinball exited with status: signal: 11 (sigsegv) (core dumped)\n";
        let _ = highlight_error_keywords(text, &style);
    }

    #[test]
    fn highlight_finds_keywords_in_ascii_text() {
        let style = egui::Style::default();
        let _ = highlight_error_keywords("error: panicked at foo.rs", &style);
    }

    #[test]
    fn highlight_handles_french_accents_in_path() {
        let style = egui::Style::default();
        let _ = highlight_error_keywords(
            "cwd: /home/sylvain/Téléchargements/Apollo 13/error.log\n",
            &style,
        );
    }
}
