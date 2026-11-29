use super::*;

const ASTERISK_RED: egui::Color32 = egui::Color32::from_rgb(255, 80, 80);
const NOTICE_AMBER: egui::Color32 = egui::Color32::from_rgb(232, 168, 40);

/// Last two components of a path — a whole-disk scan walks paths far too
/// long for one line, and the tail is the part that says where we are.
fn tail_of(path: &std::path::Path) -> String {
    let mut parts: Vec<_> = path
        .components()
        .rev()
        .take(2)
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    parts.reverse();
    parts.join("/")
}

/// A slow sine between 0.45 and 1.0 — visibly alive, never blinking in
/// the eye-catching sense.
fn pulse_alpha(ctx: &egui::Context) -> f32 {
    let t = ctx.input(|i| i.time) as f32;
    0.72 + 0.28 * (t * 2.2).sin()
}

impl App {
    pub(super) fn render_tables_dir_page(&mut self, ui: &mut egui::Ui) {
        theme::page_header(ui, &t!("tables_heading"), Some(&t!("tables_desc")));
        theme::section(ui, &t!("tables_section_where"), None, |ui| {
            // ---- The question that decides how many paths we need ----------
            //
            // Asked before anything else: a modern collection needs one path
            // (it is both source and destination), a bulk one needs two.
            theme::field_label(ui, &t!("merge_layout_question"));
            let mut layout_changed = false;
            if ui
                .radio_value(
                    &mut self.merge_layout_modern,
                    true,
                    t!("merge_layout_modern"),
                )
                .on_hover_text(t!("merge_layout_modern_hint"))
                .changed()
            {
                layout_changed = true;
            }
            if ui
                .radio_value(
                    &mut self.merge_layout_modern,
                    false,
                    t!("merge_layout_legacy"),
                )
                .on_hover_text(t!("merge_layout_legacy_hint"))
                .changed()
            {
                layout_changed = true;
            }
            if layout_changed {
                let _ = self.db.set_config(
                    "merge_layout_modern",
                    if self.merge_layout_modern { "1" } else { "0" },
                );
            }
            ui.add_space(12.0);

            // ---- Paths, in the order the answer implies ---------------------
            if !self.merge_layout_modern {
                let mut source = std::mem::take(&mut self.merge_src_root);
                if pick_dir_row(
                    ui,
                    "🔎",
                    &t!("merge_src_root"),
                    &t!("merge_src_root_hint"),
                    &t!("merge_src_root_picker"),
                    &mut source,
                    false,
                ) {
                    let _ = self.db.set_merge_source("root", &source);
                }
                self.merge_src_root = source;
                ui.add_space(10.0);
            }

            // The tables directory is the wizard's only mandatory field here
            // (the Next button is gated on it in mod.rs), hence the asterisk.
            let dest_label = if self.merge_layout_modern {
                t!("tables_path")
            } else {
                t!("tables_path_output")
            };
            let mut dest = std::mem::take(&mut self.tables_dir);
            pick_dir_row(
                ui,
                "📂",
                &dest_label,
                &t!("tables_dir_path_hint"),
                &t!("tables_folder_picker"),
                &mut dest,
                true,
            );
            self.tables_dir = dest;

            ui.add_space(4.0);
            if self.tables_dir.is_empty() {
                ui.colored_label(ASTERISK_RED, format!("⚠ {}", t!("tables_path_required")));
            } else {
                let path = std::path::Path::new(&self.tables_dir);
                if path.is_dir() {
                    let count = std::fs::read_dir(path)
                        .map(|entries| {
                            entries
                                .filter_map(|e| e.ok())
                                .filter(|e| e.path().is_dir())
                                .count()
                        })
                        .unwrap_or(0);
                    ui.colored_label(
                        egui::Color32::from_rgb(120, 200, 120),
                        format!("✔ {}", t!("tables_valid", count = count)),
                    );
                } else {
                    ui.colored_label(ASTERISK_RED, format!("⚠ {}", t!("tables_invalid")));
                }
            }
        });

        // ---- Import: the action, now that both ends are known ----------
        theme::section(
            ui,
            &t!("merge_section_title"),
            Some(&t!("merge_section_desc")),
            |ui| {
                self.render_merge_section(ui);
            },
        );

        // ---- Launcher tiles: black bands or filled, shown on an example ----
        theme::section(
            ui,
            &t!("tables_tiles_section"),
            Some(&t!("tables_tiles_intro")),
            |ui| {
                // The layout: the tile settings below only matter for the
                // grid and the carousel
                use super::layouts::LauncherLayout;
                ui.label(egui::RichText::new(t!("launcher_view")).strong());
                let layout_before = self.launcher_layout;
                ui.horizontal_wrapped(|ui| {
                    for l in LauncherLayout::ALL {
                        ui.radio_value(&mut self.launcher_layout, l, l.label());
                        ui.add_space(12.0);
                    }
                });
                if self.launcher_layout != layout_before {
                    let _ = self
                        .db
                        .set_config("launcher_layout", self.launcher_layout.key());
                }
                ui.add_space(10.0);
                if self.launcher_layout.uses_tiles() {
                    // What the tiles show, and where the selected clip plays
                    use super::tile_fit::TilePicture;
                    ui.label(egui::RichText::new(t!("tables_tiles_picture")).strong());
                    let picture_before = self.tile_picture;
                    ui.horizontal_wrapped(|ui| {
                        for pic in TilePicture::ALL {
                            let label = match pic {
                                TilePicture::Picture => t!("tables_tiles_picture_image"),
                                TilePicture::Wheel => t!("tables_tiles_picture_wheel"),
                            };
                            ui.radio_value(&mut self.tile_picture, pic, label);
                            ui.add_space(12.0);
                        }
                    });
                    if self.tile_picture != picture_before {
                        let _ = self.db.set_config("tile_picture", self.tile_picture.key());
                    }
                    if ui
                        .checkbox(
                            &mut self.clip_background,
                            t!("tables_tiles_clip_background"),
                        )
                        .changed()
                    {
                        let _ = self.db.set_config(
                            "clip_background",
                            if self.clip_background { "1" } else { "0" },
                        );
                        // the clip opens again, at the size it is now shown
                        self.video_last_idx = None;
                    }
                    ui.add_space(10.0);
                    // The tile shape: one small drawn tile per choice, with the
                    // picture size that fills it.
                    ui.label(egui::RichText::new(t!("tables_tiles_shape")).strong());
                    ui.label(
                        egui::RichText::new(t!("tables_tiles_shape_hint"))
                            .color(theme::pal(ui.ctx()).text_muted),
                    );
                    ui.add_space(4.0);
                    let shape_before = self.tile_shape;
                    ui.horizontal_wrapped(|ui| {
                        for shape in super::tile_shape::TileShape::ALL {
                            ui.vertical(|ui| {
                                let h = 72.0;
                                let (rect, resp) = ui.allocate_exact_size(
                                    egui::vec2(h * 16.0 / 9.0, h),
                                    egui::Sense::click(),
                                );
                                let tile = egui::Rect::from_center_size(
                                    rect.center(),
                                    egui::vec2(h * shape.ratio(), h).min(rect.size()),
                                );
                                let p = theme::pal(ui.ctx());
                                let on = self.tile_shape == shape;
                                ui.painter().rect_filled(tile, 4.0, p.surface);
                                ui.painter().rect_stroke(
                                    tile,
                                    4.0,
                                    if on {
                                        egui::Stroke::new(3.0, p.accent)
                                    } else {
                                        egui::Stroke::new(1.0, p.border)
                                    },
                                    egui::StrokeKind::Inside,
                                );
                                if resp
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    self.tile_shape = shape;
                                }
                                let (w, h) = shape.picture_size();
                                ui.radio_value(
                                    &mut self.tile_shape,
                                    shape,
                                    format!("{} · {w}×{h}", shape.key()),
                                );
                            });
                            ui.add_space(8.0);
                        }
                    });
                    if self.tile_shape != shape_before {
                        let _ = self.db.set_config("tile_shape", self.tile_shape.key());
                    }
                    ui.add_space(10.0);

                    use super::tile_fit::{BandFill, TileFit};
                    let (fit_before, bands_before) = (self.tile_fit, self.tile_bands);
                    ui.horizontal_wrapped(|ui| {
                        for fit in TileFit::ALL {
                            let label = match fit {
                                TileFit::Bands => t!("tables_tiles_fit"),
                                TileFit::Crop => t!("tables_tiles_fill"),
                                TileFit::Stretch => t!("tables_tiles_stretch"),
                            };
                            ui.vertical(|ui| {
                                let ex_h = 120.0;
                                let (rect, resp) = ui.allocate_exact_size(
                                    egui::vec2(ex_h * self.tile_shape.ratio(), ex_h),
                                    egui::Sense::click(),
                                );
                                paint_tile_example(
                                    ui,
                                    rect,
                                    fit,
                                    self.tile_bands,
                                    self.tile_fit == fit,
                                );
                                if resp
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    self.tile_fit = fit;
                                }
                                ui.radio_value(&mut self.tile_fit, fit, label);
                            });
                            ui.add_space(16.0);
                        }
                    });
                    // what fills the bands, for the whole-picture choice only
                    if self.tile_fit == TileFit::Bands {
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new(t!("tables_tiles_bands")).strong());
                        ui.horizontal_wrapped(|ui| {
                            for bands in BandFill::ALL {
                                let label = match bands {
                                    BandFill::Black => t!("tables_tiles_bands_black"),
                                    BandFill::Blur => t!("tables_tiles_bands_blur"),
                                    BandFill::Color => t!("tables_tiles_bands_color"),
                                };
                                ui.vertical(|ui| {
                                    let ex_h = 72.0;
                                    let (rect, resp) = ui.allocate_exact_size(
                                        egui::vec2(ex_h * self.tile_shape.ratio(), ex_h),
                                        egui::Sense::click(),
                                    );
                                    paint_tile_example(
                                        ui,
                                        rect,
                                        TileFit::Bands,
                                        bands,
                                        self.tile_bands == bands,
                                    );
                                    if resp
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        self.tile_bands = bands;
                                    }
                                    ui.radio_value(&mut self.tile_bands, bands, label);
                                });
                                ui.add_space(12.0);
                            }
                        });
                    }
                    if self.tile_fit != fit_before {
                        let _ = self.db.set_config("tile_fit", self.tile_fit.key());
                    }
                    if self.tile_bands != bands_before {
                        let _ = self.db.set_config("tile_bands", self.tile_bands.key());
                    }
                }
                ui.add_space(8.0);
                // preview clips from VPinMediaDB, fetched on demand by the launcher (on by default)
                let mut videos = self.db.get_config("media_videos").as_deref() != Some("0");
                if ui
                    .checkbox(&mut videos, t!("tables_tiles_videos"))
                    .changed()
                {
                    let _ = self
                        .db
                        .set_config("media_videos", if videos { "1" } else { "0" });
                }
            },
        );

        // ---- Maintenance: rescan / patches / catalog. Kept open because
        // these settings are scan-time and users need them visible to make
        // a deliberate choice. Placed before the layout reference, which is
        // documentation rather than something to act on.
        theme::section(ui, &t!("tables_maintenance_section"), None, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new(t!("launcher_rebuild"))
                        .strong()
                        .color(theme::pal(ui.ctx()).error),
                );
                ui.label(t!("tables_rebuild_desc"));
            });

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui
                    .checkbox(&mut self.jsm174_patching, t!("tables_vbs_patch_toggle"))
                    .changed()
                    && let Err(e) = self.db.set_jsm174_patching_enabled(self.jsm174_patching)
                {
                    log::error!("Failed to persist jsm174_patching_enabled: {e}");
                }
                help_marker(ui, &t!("tables_vbs_patch_desc"));
            });

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui
                    .checkbox(&mut self.b2s_dmd, t!("tables_b2s_dmd_toggle"))
                    .changed()
                    && let Err(e) = self.db.set_b2s_dmd_enabled(self.b2s_dmd)
                {
                    log::error!("Failed to persist b2s_dmd_enabled: {e}");
                }
                help_marker(ui, &t!("tables_b2s_dmd_desc"));
            });

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui
                    .checkbox(&mut self.catalog_enrichment, t!("tables_catalog_toggle"))
                    .changed()
                    && let Err(e) = self
                        .db
                        .set_catalog_enrichment_enabled(self.catalog_enrichment)
                {
                    log::error!("Failed to persist catalog_enrichment_enabled: {e}");
                }
                help_marker(ui, &t!("tables_catalog_desc"));
            });
        });

        // ---- Reference: what the modern layout actually looks like -----
        theme::section(ui, &t!("tables_help_section"), None, |ui| {
            ui.label(t!("tables_structure"));
            ui.add_space(4.0);
            ui.code(t!("tables_structure_tree").to_string());

            ui.add_space(6.0);
            ui.colored_label(theme::pal(ui.ctx()).warning, t!("tables_formats_supported"));
            ui.colored_label(theme::pal(ui.ctx()).error, t!("tables_formats_unsupported"));

            ui.add_space(8.0);
            ui.label(t!("tables_modifiable"));
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                ui.label("📖");
                ui.label(t!("tables_tips_patch_desc"));
                ui.hyperlink_to(
                    t!("tables_tips_info_here"),
                    t!("tables_tips_patch_url").to_string(),
                );
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("\u{1F527}\u{FE0E}");
                ui.label(t!("tables_tips_webp_desc"));
                ui.hyperlink_to(
                    t!("tables_tips_info_here"),
                    t!("tables_tips_webp_url").to_string(),
                );
            });
        });
    }

    fn render_merge_section(&mut self, ui: &mut egui::Ui) {
        use crate::merge::{MergeEvent, MergeMode, MergeStrategy};

        // Drain any pending events from a running worker into self.merge_log.
        let mut received_done = false;
        if let Some(rx) = &self.merge_progress_rx {
            while let Ok(ev) = rx.try_recv() {
                match &ev {
                    MergeEvent::ScanProgress {
                        files,
                        dirs,
                        folder,
                    } => {
                        self.merge_scan_files = *files;
                        self.merge_scan_dirs = *dirs;
                        self.merge_busy_with = tail_of(folder);
                        continue; // a moving counter, not a log line
                    }
                    MergeEvent::ScanDone {
                        files,
                        dirs,
                        tables,
                    } => {
                        self.merge_scan_files = *files;
                        self.merge_scan_dirs = *dirs;
                        self.merge_table_total = *tables;
                        self.merge_scan_finished = true;
                    }
                    MergeEvent::TableStarted { name, index, total }
                    | MergeEvent::TableSkipped {
                        name, index, total, ..
                    } => {
                        // Skipped tables count towards the bar too, or it
                        // stalls short of the end on a collection full of
                        // duplicates.
                        self.merge_table_index = *index;
                        self.merge_table_total = *total;
                        self.merge_busy_with = name.clone();
                    }
                    // An absence is not an event, and "dry run" on every
                    // line is the mode, not news: both drowned the log
                    // in noise a hundred lines deep.
                    MergeEvent::AssetSkipped {
                        reason:
                            crate::merge::SkipReason::SourceMissing | crate::merge::SkipReason::DryRun,
                        ..
                    } => continue,
                    MergeEvent::Done(report) => {
                        if self.merge_dry_run_report.is_none() {
                            self.merge_dry_run_report = Some(report.clone());
                        }
                        received_done = true;
                    }
                    _ => {}
                }
                self.merge_log.push(ev);
            }
        }
        if received_done {
            self.merge_running = false;
            self.merge_progress_rx = None;
            self.merge_cancel = None;
        }

        // Not a collapsible section: bundling the collection is what this
        // page is for, not an optional extra.
        {
            // Where the files will land, spelled out — the whole point of
            // the question above is that these two cases differ.
            ui.horizontal_wrapped(|ui| {
                ui.label("📍");
                ui.colored_label(
                    NOTICE_AMBER,
                    match (self.merge_layout_modern, self.tables_dir.trim().is_empty()) {
                        (true, true) => t!("merge_in_place_notice").to_string(),
                        (true, false) => t!(
                            "merge_in_place_notice_path",
                            path = self.tables_dir.as_str()
                        )
                        .to_string(),
                        (false, true) => t!("merge_destination_notice").to_string(),
                        (false, false) => t!(
                            "merge_destination_notice_path",
                            path = self.tables_dir.as_str()
                        )
                        .to_string(),
                    },
                );
            });

            // Copy or move only means something when files come from
            // somewhere else.
            if !self.merge_layout_modern {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(t!("merge_strategy_label")).strong());
                    help_marker(ui, &t!("merge_strategy_help"));
                });
                let mut strategy = self.merge_strategy;
                let mut strategy_changed = false;
                ui.horizontal(|ui| {
                    if ui
                        .radio_value(
                            &mut strategy,
                            MergeStrategy::Copy,
                            t!("merge_strategy_copy"),
                        )
                        .on_hover_text(t!("tables_dir_merge_strategy_copy_hint"))
                        .changed()
                    {
                        strategy_changed = true;
                    }
                    if ui
                        .radio_value(
                            &mut strategy,
                            MergeStrategy::Move,
                            t!("merge_strategy_move"),
                        )
                        .on_hover_text(t!("tables_dir_merge_strategy_move_hint"))
                        .changed()
                    {
                        strategy_changed = true;
                    }
                });
                if strategy_changed {
                    self.merge_strategy = strategy;
                    let _ = self.db.set_merge_strategy(strategy.as_db_str());
                }
            }

            ui.add_space(10.0);

            let tables_dir_set =
                !self.tables_dir.is_empty() && std::path::Path::new(&self.tables_dir).is_dir();
            let source_set = self.merge_layout_modern
                || std::path::Path::new(self.merge_src_root.trim()).is_dir();
            let ready = tables_dir_set && source_set;

            ui.horizontal(|ui| {
                let dry_btn = ui
                    .add_enabled(
                        ready && !self.merge_running,
                        egui::Button::new(t!("merge_dry_run")),
                    )
                    .on_hover_text(t!("tables_dir_merge_dry_run_hint"))
                    .on_disabled_hover_text(t!("merge_run_disabled_tooltip"));
                if dry_btn.clicked() {
                    self.start_merge_run(MergeMode::DryRun, ui.ctx());
                }

                let can_commit =
                    ready && !self.merge_running && self.merge_dry_run_report.is_some();
                let commit_btn = ui
                    .add_enabled(can_commit, egui::Button::new(t!("merge_confirm_apply")))
                    .on_hover_text(t!("tables_dir_merge_apply_hint"))
                    .on_disabled_hover_text(t!("merge_apply_disabled_tooltip"));
                if commit_btn.clicked() {
                    self.start_merge_run(MergeMode::Commit, ui.ctx());
                }

                if self.merge_running {
                    let cancel_btn = ui
                        .button(t!("merge_cancel"))
                        .on_hover_text(t!("tables_dir_merge_cancel_hint"));
                    if cancel_btn.clicked()
                        && let Some(c) = &self.merge_cancel
                    {
                        c.store(true, std::sync::atomic::Ordering::SeqCst);
                    }
                }
            });

            // ---- Two-step progress ------------------------------------
            // Step 1 has no known total (that is the point of a recursive
            // scan), so it spins; step 2 fills as tables are bundled.
            if self.merge_running || self.merge_scan_finished {
                ui.add_space(6.0);
                if !self.merge_scan_finished {
                    ui.add(
                        egui::ProgressBar::new(0.0)
                            .animate(self.merge_running)
                            .text(t!(
                                "merge_step_scan",
                                files = self.merge_scan_files,
                                dirs = self.merge_scan_dirs
                            )),
                    );
                } else {
                    let fraction = if self.merge_table_total == 0 {
                        1.0
                    } else {
                        self.merge_table_index as f32 / self.merge_table_total as f32
                    };
                    ui.add(
                        egui::ProgressBar::new(fraction)
                            .animate(self.merge_running)
                            .text(t!(
                                "merge_step_import",
                                current = self.merge_table_index,
                                total = self.merge_table_total
                            )),
                    );
                    ui.label(
                        egui::RichText::new(t!(
                            "merge_step_scan_done",
                            files = self.merge_scan_files,
                            dirs = self.merge_scan_dirs
                        ))
                        .weak(),
                    );
                }
                // Name what is being handled, breathing gently: on a hard
                // disk a single big table can hold the bar still for
                // seconds, and a still bar reads as a crash.
                if self.merge_running && !self.merge_busy_with.is_empty() {
                    let pulse = pulse_alpha(ui.ctx());
                    ui.label(
                        egui::RichText::new(&self.merge_busy_with)
                            .weak()
                            .color(ui.visuals().weak_text_color().gamma_multiply(pulse)),
                    );
                    ui.ctx().request_repaint();
                }
            }

            if let Some(report) = &self.merge_dry_run_report {
                ui.add_space(6.0);
                ui.label(t!(
                    "merge_progress",
                    tables = report.tables_processed,
                    found = report.assets_found,
                    applied = report.assets_applied,
                    skipped = report.assets_skipped
                ));
                if report.tables_skipped > 0 {
                    ui.colored_label(
                        NOTICE_AMBER,
                        t!("merge_tables_skipped", count = report.tables_skipped),
                    );
                }
                if report.tables_sample_skipped > 0 {
                    ui.colored_label(
                        NOTICE_AMBER,
                        t!(
                            "merge_samples_skipped",
                            count = report.tables_sample_skipped
                        ),
                    );
                }
            }

            if !self.merge_log.is_empty() {
                ui.add_space(6.0);
                egui::ScrollArea::vertical()
                    .max_height(220.0)
                    .auto_shrink([false, false])
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        let start = self.merge_log.len().saturating_sub(400);
                        for ev in &self.merge_log[start..] {
                            render_merge_event(ui, ev);
                        }
                    });
            }
        }

        if self.merge_running {
            ui.ctx().request_repaint();
        }
    }

    fn start_merge_run(&mut self, mode: crate::merge::MergeMode, _ctx: &egui::Context) {
        if self.tables_dir.is_empty() {
            return;
        }
        self.merge_log.clear();
        self.merge_scan_files = 0;
        self.merge_scan_dirs = 0;
        self.merge_scan_finished = false;
        self.merge_table_index = 0;
        self.merge_table_total = 0;
        self.merge_busy_with.clear();
        if matches!(mode, crate::merge::MergeMode::DryRun) {
            self.merge_dry_run_report = None;
        }
        let output_root = std::path::PathBuf::from(&self.tables_dir);
        let scan_root = if self.merge_layout_modern {
            output_root.clone()
        } else {
            std::path::PathBuf::from(self.merge_src_root.trim())
        };
        let (rx, cancel, _handle) = crate::merge::spawn(crate::merge::MergeConfig {
            scan_root,
            output_root,
            // In place there is nothing to copy or move: tables stay put.
            strategy: if self.merge_layout_modern {
                crate::merge::MergeStrategy::Copy
            } else {
                self.merge_strategy
            },
            mode,
        });
        self.merge_progress_rx = Some(rx);
        self.merge_cancel = Some(cancel);
        self.merge_running = true;
    }
}

/// One labelled directory row: icon, label, optional mandatory marker,
/// help bubble, text field and a browse button. The picker opens where
/// the current value points — left to itself the OS dialog lands in the
/// process's working directory, which is never what the user meant.
fn pick_dir_row(
    ui: &mut egui::Ui,
    icon: &str,
    label: &str,
    hint: &str,
    picker_title: &str,
    value: &mut String,
    mandatory: bool,
) -> bool {
    ui.horizontal(|ui| {
        ui.label(icon);
        ui.label(egui::RichText::new(label).strong());
        if mandatory {
            ui.colored_label(ASTERISK_RED, "*");
        }
        help_marker(ui, hint);
    });
    let mut changed = false;
    ui.horizontal(|ui| {
        if ui.text_edit_singleline(value).changed() {
            changed = true;
        }
        if super::mnemonic::button(
            ui,
            &t!("tables_browse"),
            &t!("tables_browse", locale = "en"),
            &t!("tables_dir_browse_hint"),
            true,
            false,
        ) {
            let mut dialog = rfd::FileDialog::new().set_title(picker_title);
            let current = std::path::Path::new(value.trim());
            if current.is_dir() {
                dialog = dialog.set_directory(current);
            }
            if let Some(path) = dialog.pick_folder() {
                *value = path.to_string_lossy().into_owned();
                changed = true;
            }
        }
    });
    changed
}

fn render_merge_event(ui: &mut egui::Ui, ev: &crate::merge::MergeEvent) {
    use crate::merge::MergeEvent::*;
    let green = egui::Color32::from_rgb(120, 200, 120);
    let red = egui::Color32::from_rgb(220, 110, 110);
    let yellow = egui::Color32::from_rgb(220, 200, 120);
    let weak = egui::Color32::from_gray(170);
    match ev {
        ScanProgress { .. } => {}
        ScanDone {
            files,
            dirs,
            tables,
        } => {
            ui.colored_label(
                weak,
                t!(
                    "merge_log_indexed",
                    files = files,
                    dirs = dirs,
                    tables = tables
                ),
            );
        }
        TableStarted { name, index, total } => {
            ui.colored_label(weak, format!("▸ [{index}/{total}] {name}"));
        }
        TableSkipped {
            name,
            index,
            total,
            src,
            kept,
        } => {
            ui.colored_label(
                yellow,
                format!(
                    "▸ [{index}/{total}] {name} — {}",
                    t!(
                        "merge_table_duplicate",
                        src = src.display().to_string(),
                        kept = kept.display().to_string()
                    )
                ),
            );
        }
        AssetFound { kind, src, .. } => {
            ui.colored_label(green, format!("  + {} : {}", kind.label(), src.display()));
        }
        AssetApplied { kind, dst } => {
            ui.colored_label(green, format!("  ✔ {} → {}", kind.label(), dst.display()));
        }
        AssetSkipped { kind, .. } => {
            // Only "already present" survives the drain filter.
            ui.colored_label(
                yellow,
                format!(
                    "  · {} — {}",
                    kind.label(),
                    t!("merge_skip_already_present")
                ),
            );
        }
        AssetError { kind, msg } => {
            ui.colored_label(red, format!("  ! {} : {msg}", kind.label()));
        }
        TableDone { .. } => {}
        Done(report) => {
            ui.add_space(4.0);
            ui.colored_label(
                green,
                t!(
                    "merge_log_done",
                    tables = report.tables_processed,
                    found = report.assets_found,
                    applied = report.assets_applied
                ),
            );
            // The skipped/sample tallies live in the summary just above
            // the log — repeating them here read as two different results.
        }
    }
}

/// An example tile: a picture wider than the tile (circle in the middle, red
/// frame on its edges), shown whole with black bands or filling the tile.
fn paint_tile_example(
    ui: &egui::Ui,
    rect: egui::Rect,
    fit: super::tile_fit::TileFit,
    bands: super::tile_fit::BandFill,
    selected: bool,
) {
    use super::tile_fit::{BandFill, TileFit};
    let p = theme::pal(ui.ctx());
    let painter = ui.painter_at(rect);
    let blue = egui::Color32::from_rgb(20, 40, 110);
    let yellow = egui::Color32::from_rgb(240, 180, 40);
    // a 16:9 picture in the tile (a square one in a wide tile)
    let (pw, ph) = if rect.width() / rect.height() > 1.5 {
        (1.0f32, 1.0f32)
    } else {
        (16.0f32, 9.0f32)
    };
    let fitted = |scale: f32| {
        egui::Rect::from_center_size(rect.center(), egui::vec2(pw * scale, ph * scale))
    };
    let pic = match fit {
        TileFit::Bands => fitted((rect.width() / pw).min(rect.height() / ph)),
        TileFit::Crop => fitted((rect.width() / pw).max(rect.height() / ph)),
        TileFit::Stretch => rect,
    };
    let ground = match (fit, bands) {
        (TileFit::Bands, BandFill::Blur) => egui::Color32::from_rgb(40, 40, 60),
        (TileFit::Bands, BandFill::Color) => blue,
        _ => egui::Color32::BLACK,
    };
    painter.rect_filled(rect, 6.0, ground);
    let clip = painter.with_clip_rect(rect.shrink(1.0));
    if fit == TileFit::Bands && bands == BandFill::Blur {
        // the picture enlarged behind itself, soft and dark
        let behind = fitted((rect.width() / pw).max(rect.height() / ph));
        clip.rect_filled(behind, 0.0, egui::Color32::from_rgb(12, 22, 60));
        for k in 0..4 {
            let r = behind.height() * (0.42 - k as f32 * 0.05);
            let a = 40 + k * 20;
            clip.circle_filled(
                behind.center(),
                r,
                egui::Color32::from_rgba_unmultiplied(130, 100, 30, a as u8),
            );
        }
    }
    clip.rect_filled(pic, 0.0, blue);
    // the disc follows the picture: an ellipse when it is stretched
    let disc = if fit == TileFit::Stretch {
        let s = (rect.width() / pw).min(rect.height() / ph) * 0.32;
        egui::vec2(
            s * pw * rect.width() / (pw * s / 0.32).max(1.0),
            s * ph * rect.height() / (ph * s / 0.32).max(1.0),
        )
    } else {
        egui::Vec2::splat(pic.height() * 0.32)
    };
    clip.add(egui::Shape::ellipse_filled(pic.center(), disc, yellow));
    clip.text(
        pic.center(),
        egui::Align2::CENTER_CENTER,
        "PINBALL",
        egui::FontId::proportional(disc.y * 0.5),
        blue,
    );
    clip.rect_stroke(
        pic,
        0.0,
        egui::Stroke::new(3.0, egui::Color32::from_rgb(220, 40, 40)),
        egui::StrokeKind::Inside,
    );
    painter.rect_stroke(
        rect,
        6.0,
        if selected {
            egui::Stroke::new(3.0, p.accent)
        } else {
            egui::Stroke::new(1.0, p.border)
        },
        egui::StrokeKind::Inside,
    );
}
