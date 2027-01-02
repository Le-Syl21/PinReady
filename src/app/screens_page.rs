use super::*;

/// VPX's range for `[Player] ScreenPlayerZ`, the height of the player's eyes
/// above the playfield screen, in cm. Its default is 70.
pub(super) const EYE_HEIGHT_MIN: f32 = 30.0;
pub(super) const EYE_HEIGHT_MAX: f32 = 100.0;
/// The eyes sit about this far below the top of the head, in cm.
pub(super) const EYES_BELOW_HEAD: f32 = 12.0;

/// The eye height of a player standing at a lockbar, before VPX's range is
/// applied: what the two heights of the cabinet drawing add up to.
fn raw_eye_height(player_height: f32, lockbar_height: f32) -> f32 {
    player_height - EYES_BELOW_HEAD - lockbar_height
}

/// The eye height of a player standing at a lockbar, inside VPX's range.
pub(super) fn eye_height(player_height: f32, lockbar_height: f32) -> f32 {
    raw_eye_height(player_height, lockbar_height).clamp(EYE_HEIGHT_MIN, EYE_HEIGHT_MAX)
}

/// The eye height to keep once the cabinet drawing has been shown. `current`
/// is what the ini held: it stands for as long as the two heights it gave
/// have not moved, outside VPX's range too (a value set by hand is not
/// rewritten just because the page was opened). Once one of them moves, the
/// eye height follows, inside the range.
fn eye_height_after_edit(current: f32, player_height: f32, lockbar_height: f32) -> f32 {
    if (raw_eye_height(player_height, lockbar_height) - current).abs() < 0.01 {
        current
    } else {
        eye_height(player_height, lockbar_height)
    }
}

impl App {
    pub(super) fn render_screens_page(&mut self, ui: &mut egui::Ui) {
        // System probe — shown only on the first wizard page so users
        // filing a bug report can screenshot the very first screen and
        // already have OS / display server / desktop pinned to it.
        let sys = crate::system_info::detect();
        theme::page_header(
            ui,
            &t!("screens_heading"),
            Some(&format!(
                "{}{} {} \u{00b7} PinReady v{}",
                theme::clean(&t!("system_detected")),
                // French puts a space before the colon
                if rust_i18n::locale().starts_with("fr") {
                    " :"
                } else {
                    ":"
                },
                sys.one_liner(),
                crate::VERSION,
            )),
        );

        // Language first: everything below reads in it.
        theme::section(
            ui,
            &t!("screens_section_language"),
            Some(&t!("screens_language_hint")),
            |ui| {
                let prev_lang = self.selected_language;
                let current_label = LANGUAGE_OPTIONS
                    .get(self.selected_language)
                    .map(|(_, l)| *l)
                    .unwrap_or("English");
                egui::ComboBox::from_id_salt("lang_combo")
                    .selected_text(current_label)
                    .width(220.0)
                    .show_ui(ui, |ui| {
                        for (idx, (_code, label)) in LANGUAGE_OPTIONS.iter().enumerate() {
                            ui.selectable_value(&mut self.selected_language, idx, *label);
                        }
                    });
                if self.selected_language != prev_lang {
                    let (code, _) = LANGUAGE_OPTIONS[self.selected_language];
                    i18n::set_locale(code);
                    let _ = self.db.set_config("language", code);
                }
            },
        );

        // Visual Pinball installation
        theme::section(
            ui,
            &t!("vpx_install_title"),
            Some(&t!("vpx_install_intro")),
            |ui| {
                let mode_before = self.vpx_install_mode;
                ui.horizontal(|ui| {
                    ui.radio_value(
                        &mut self.vpx_install_mode,
                        VpxInstallMode::Auto,
                        t!("vpx_auto_install"),
                    );
                    help_marker(ui, &t!("screens_vpx_auto_hint"));
                });
                // A manual install never checks for updates at startup, so
                // switching to automatic must ask now: without it the page
                // only showed the installed version, with no way to update.
                if mode_before == VpxInstallMode::Manual
                    && self.vpx_install_mode == VpxInstallMode::Auto
                    && self.update_check_rx.is_none()
                    && self.vpx_latest_release.is_none()
                {
                    self.update_check_rx = Self::spawn_update_check(&self.vpx_fork_repo);
                }
                if self.vpx_install_mode == VpxInstallMode::Auto {
                    ui.indent("auto_install", |ui| {
                        if let Some(ref release) = self.vpx_latest_release {
                            ui.label(t!("vpx_version_available", tag = release.tag.as_str()));
                            let size_mb = release.asset_size / (1024 * 1024);
                            ui.label(t!(
                                "vpx_artifact_info",
                                name = release.asset_name.as_str(),
                                size = size_mb
                            ));
                        } else if self.update_check_rx.is_some() {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(t!("vpx_checking"));
                            });
                            ui.ctx().request_repaint();
                        } else if !self.vpx_installed_tag.is_empty() {
                            ui.label(t!(
                                "vpx_version_installed",
                                tag = self.vpx_installed_tag.as_str()
                            ));
                        } else {
                            ui.label(t!("vpx_no_version"));
                        }

                        if self.update_downloading {
                            let (current, total) = self.update_progress;
                            if total > 0 {
                                let pct = current as f32 / total as f32;
                                let mb = current / (1024 * 1024);
                                let total_mb = total / (1024 * 1024);
                                ui.add(
                                    egui::ProgressBar::new(pct).text(format!("{mb}/{total_mb} MB")),
                                );
                            } else {
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label(t!("vpx_extracting"));
                                });
                            }
                            ui.ctx().request_repaint();
                        } else if let Some(release) = self.vpx_latest_release.clone() {
                            // Already on the latest build is not a reason to hide the
                            // button: a botched install has to be repairable, and the
                            // page looked broken without it. Name the destination the
                            // same way the head-tracking button does.
                            let label = if self.vpx_installed_tag.is_empty() {
                                t!("vpx_install_button")
                            } else if release.tag == self.vpx_installed_tag {
                                t!("vpx_reinstall_button", tag = release.tag.as_str())
                            } else {
                                t!(
                                    "vpx_update_button_to",
                                    from = self.vpx_installed_tag.as_str(),
                                    to = release.tag.as_str()
                                )
                            };
                            if super::mnemonic::button(
                                ui,
                                &label,
                                "Install",
                                &t!("screens_vpx_install_button_hint"),
                                true,
                                false,
                            ) {
                                self.start_vpx_download(&release);
                            }
                        }

                        if let Some(ref err) = self.update_error {
                            ui.colored_label(
                                theme::pal(ui.ctx()).error,
                                t!("vpx_install_error", msg = err.as_str()),
                            );
                        }

                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label(t!("vpx_install_dir_label"));
                            help_marker(ui, &t!("vpx_install_dir_hint"));
                        });
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.vpx_install_dir)
                                    .desired_width(400.0),
                            );
                            if super::mnemonic::button(
                                ui,
                                &t!("vpx_browse"),
                                &t!("vpx_browse", locale = "en"),
                                &t!("screens_vpx_browse_dir_hint"),
                                true,
                                false,
                            ) && let Some(path) = rfd::FileDialog::new()
                                .set_title(t!("vpx_install_dir_picker"))
                                .set_directory(&self.vpx_install_dir)
                                .pick_folder()
                            {
                                self.vpx_install_dir = path.display().to_string();
                            }
                        });
                    });
                }

                ui.horizontal(|ui| {
                    ui.radio_value(
                        &mut self.vpx_install_mode,
                        VpxInstallMode::Manual,
                        t!("vpx_manual_install"),
                    );
                    help_marker(ui, &t!("screens_vpx_manual_hint"));
                });
                if self.vpx_install_mode == VpxInstallMode::Manual {
                    ui.indent("manual_install", |ui| {
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.vpx_exe_path)
                                    .desired_width(400.0),
                            )
                            .on_hover_text(t!("screens_vpx_exe_hint"));
                            if super::mnemonic::button(
                                ui,
                                &t!("vpx_browse"),
                                &t!("vpx_browse", locale = "en"),
                                &t!("screens_vpx_browse_exe_hint"),
                                true,
                                false,
                            ) {
                                // On macOS, .app bundles are directories — use pick_folder
                                // as fallback so users can select them.
                                let picked = if cfg!(target_os = "macos") {
                                    rfd::FileDialog::new()
                                        .set_title(t!("vpx_file_picker"))
                                        .pick_file()
                                        .or_else(|| {
                                            rfd::FileDialog::new()
                                                .set_title(t!("vpx_file_picker"))
                                                .pick_folder()
                                        })
                                } else {
                                    rfd::FileDialog::new()
                                        .set_title(t!("vpx_file_picker"))
                                        .pick_file()
                                };
                                if let Some(path) = picked {
                                    self.vpx_exe_path = path.display().to_string();
                                }
                            }
                        });
                        let resolved =
                            updater::resolve_vpx_exe(std::path::Path::new(&self.vpx_exe_path));
                        let vpx_exists = resolved.is_file();
                        if !vpx_exists && !self.vpx_exe_path.is_empty() {
                            ui.colored_label(
                                theme::pal(ui.ctx()).error,
                                format!("⚠ {}", t!("vpx_file_not_found")),
                            );
                        }
                        if cfg!(target_os = "windows")
                            && vpx_exists
                            && updater::is_windows_editor_build(&resolved)
                        {
                            ui.colored_label(
                                theme::pal(ui.ctx()).warning,
                                format!("⚠ {}", t!("vpx_editor_build")),
                            );
                        }
                        // A VPX downloaded with a browser can be stopped by the
                        // system (SmartScreen, Gatekeeper); say so, and how to lift it.
                        if vpx_exists && let Some(block) = updater::launch_block(&resolved) {
                            let help = match block {
                                updater::LaunchBlock::WindowsInternetMark => {
                                    t!("vpx_blocked_help_windows")
                                }
                                updater::LaunchBlock::MacQuarantine => {
                                    t!("vpx_blocked_help_macos")
                                }
                            };
                            ui.horizontal_wrapped(|ui| {
                                ui.colored_label(
                                    theme::pal(ui.ctx()).warning,
                                    format!("⚠ {}", t!("vpx_blocked_label")),
                                );
                                help_marker(ui, &help);
                            });
                        }
                    });
                }

                ui.add_space(4.0);
                ui.label(egui::RichText::new(t!("vpx_validated_on")).weak().italics());
            },
        );

        // The screens: how many, how they are used, which one does what
        theme::section(
            ui,
            &t!("screens_section_screens"),
            Some(&t!("screens_section_screens_intro")),
            |ui| {
                ui.horizontal(|ui| {
                    theme::field_label(ui, &t!("screens_count_label"));
                    help_marker(ui, &t!("screens_count_hint"));
                });
                ui.horizontal(|ui| {
                    for n in 1..=4 {
                        let label = match n {
                            1 => t!("screens_1"),
                            2 => t!("screens_2"),
                            3 => t!("screens_3"),
                            _ => t!("screens_4"),
                        };
                        if ui.radio_value(&mut self.screen_count, n, label).changed() {
                            // Re-assign roles based on new screen count
                            for (i, display) in self.displays.iter_mut().enumerate() {
                                let roles = [
                                    DisplayRole::Playfield,
                                    DisplayRole::Backglass,
                                    DisplayRole::Dmd,
                                    DisplayRole::Topper,
                                ];
                                display.role = if i < self.screen_count {
                                    roles.get(i).copied().unwrap_or(DisplayRole::Unused)
                                } else {
                                    DisplayRole::Unused
                                };
                            }
                        }
                    }
                });

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    theme::field_label(ui, &t!("screens_display_mode"));
                    help_marker(ui, &t!("screens_display_mode_help"));
                });
                ui.horizontal(|ui| {
                    ui.radio_value(&mut self.view_mode, 0, t!("screens_mode_desktop"))
                        .on_hover_text(t!("screens_mode_desktop_hint"));
                    ui.radio_value(&mut self.view_mode, 1, t!("screens_mode_cabinet"))
                        .on_hover_text(t!("screens_mode_cabinet_hint"));
                    // BGSet 2 is VPX's "Desktop (no FSS)": the desktop view
                    // on every table, where 0 takes the Full Single Screen
                    // view of the tables that have one.
                    ui.radio_value(&mut self.view_mode, 2, t!("screens_mode_desktop_no_fss"))
                        .on_hover_text(t!("screens_mode_desktop_no_fss_hint"));
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.disable_touch, t!("screens_disable_touch"));
                    help_marker(ui, &t!("screens_disable_touch_hint"));
                });
                // External DMD checkbox — only relevant when no screen has DMD role
                let has_dmd_screen = self.displays.iter().any(|d| d.role == DisplayRole::Dmd);
                if !has_dmd_screen {
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut self.external_dmd, t!("screens_external_dmd"));
                        help_marker(ui, &t!("screens_external_dmd_hint"));
                    });
                    if self.external_dmd {
                        self.zedmd_search_ui(ui);
                    }
                } else {
                    self.external_dmd = false;
                }

                ui.add_space(12.0);
                if self.displays.is_empty() {
                    ui.label(t!("screens_no_displays"));
                    return;
                }
                egui::Grid::new("displays_grid")
                    .striped(true)
                    .min_col_width(80.0)
                    .show(ui, |ui| {
                        ui.strong(t!("screens_col_screen"));
                        ui.strong(t!("screens_col_resolution"));
                        ui.strong(t!("screens_col_hz"));
                        ui.horizontal(|ui| {
                            ui.strong(t!("screens_col_size"));
                            help_marker(ui, &t!("screens_physical_size_hint"));
                        });
                        ui.horizontal(|ui| {
                            ui.strong(t!("screens_col_role"));
                            help_marker(ui, &t!("screens_role_hint"));
                        });
                        ui.end_row();

                        let available_roles: Vec<DisplayRole> = DisplayRole::all()
                            .iter()
                            .copied()
                            .filter(|r| {
                                *r == DisplayRole::Unused
                                    || match r {
                                        DisplayRole::Playfield => self.screen_count >= 1,
                                        DisplayRole::Backglass => self.screen_count >= 2,
                                        DisplayRole::Dmd => self.screen_count >= 3,
                                        DisplayRole::Topper => self.screen_count >= 4,
                                        DisplayRole::Unused => true,
                                    }
                            })
                            .collect();

                        for (row, display) in self.displays.iter_mut().enumerate() {
                            // Name + inches
                            let label = if let Some(inches) = display.size_inches {
                                format!("{} ({}\")", display.name, inches)
                            } else {
                                display.name.clone()
                            };
                            ui.label(&label);
                            ui.label(format!("{}x{}", display.width, display.height));
                            ui.label(format!("{:.0} Hz", display.refresh_rate));
                            // Physical size mm (editable)
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::DragValue::new(&mut display.width_mm)
                                        .speed(1)
                                        .suffix(" mm"),
                                );
                                ui.label("x");
                                ui.add(
                                    egui::DragValue::new(&mut display.height_mm)
                                        .speed(1)
                                        .suffix(" mm"),
                                );
                            });

                            // By row, not name: two screens of the same model (or
                            // virtual ones) share a name, and the combos an id.
                            egui::ComboBox::from_id_salt(("role", row))
                                .selected_text(t!(display.role.label()))
                                .show_ui(ui, |ui| {
                                    for role in &available_roles {
                                        ui.selectable_value(
                                            &mut display.role,
                                            *role,
                                            t!(role.label()),
                                        );
                                    }
                                });
                            ui.end_row();
                        }
                    });

                // The OS usually picks a screen's preferred mode, not its fastest.
                // Only the playfield matters for the frame rate; PinReady does not
                // change the mode itself, it tells the player where to do it.
                if let Some(pf) = self
                    .displays
                    .iter()
                    .find(|d| d.role == DisplayRole::Playfield)
                    && let Some((w, h, hz)) = pf.best_mode
                {
                    ui.add_space(8.0);
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        t!(
                            "screens_better_mode",
                            best = format!("{w}\u{d7}{h} \u{b7} {hz:.0} Hz"),
                            current = format!(
                                "{}\u{d7}{} \u{b7} {:.0} Hz",
                                pf.width, pf.height, pf.refresh_rate
                            )
                        ),
                    );
                }

                // TVs and bare panels report sizes nothing here can correct: point
                // their owners at a database of real panel sizes.
                let suspects: Vec<&str> = self
                    .displays
                    .iter()
                    .filter(|d| crate::screens::size_looks_wrong(d))
                    .map(|d| d.name.as_str())
                    .collect();
                if !suspects.is_empty() {
                    ui.add_space(8.0);
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        t!("screens_size_suspect", names = suspects.join(", ")),
                    );
                    ui.hyperlink_to(
                        t!("screens_size_lookup"),
                        "https://www.displayspecifications.com/en",
                    );
                }
            },
        );

        if self.view_mode == 1 {
            theme::section(
                ui,
                &t!("cabinet_dimensions"),
                Some(&t!("cabinet_drag_hint")),
                |ui| {
                    ui.horizontal(|ui| {
                        self.render_cabinet_schema(ui);
                        self.render_cabinet_values(ui);
                    });
                },
            );
        }

        // Start over. Two clicks, because it throws away every answer given
        // so far — last on the first page, where someone who wants a clean
        // slate comes looking.
        theme::section(
            ui,
            &t!("screens_section_reset"),
            Some(&t!("config_reset_hint")),
            |ui| {
                ui.horizontal(|ui| {
                    if self.reset_armed {
                        if ui
                            .button(
                                egui::RichText::new(t!("config_reset_confirm"))
                                    .color(theme::pal(ui.ctx()).error),
                            )
                            .clicked()
                        {
                            match self.db.reset_config() {
                                Ok(()) => {
                                    log::info!("Configuration reset — restarting the wizard");
                                    // Order matters: move the old ini aside first, so
                                    // the rewrite the restart rearms starts from
                                    // nothing and produces VPX's own defaults.
                                    Self::archive_vpx_ini();
                                    self.restart_wizard();
                                }
                                Err(e) => log::error!("Configuration reset failed: {e:#}"),
                            }
                            self.reset_armed = false;
                        }
                        if ui.button(t!("config_reset_cancel")).clicked() {
                            self.reset_armed = false;
                        }
                    } else if ui
                        .button(t!("config_reset"))
                        .on_hover_text(t!("config_reset_hint"))
                        .clicked()
                    {
                        self.reset_armed = true;
                    }
                });
            },
        );
    }

    /// Draw the interactive side-view schema (cabinet, player, drag handles).
    fn render_cabinet_schema(&mut self, ui: &mut egui::Ui) {
        let schema_size = egui::vec2(450.0, 500.0);
        let (rect, response) = ui.allocate_exact_size(schema_size, egui::Sense::click_and_drag());
        let painter = ui.painter_at(rect);

        let scale = 2.0_f32;
        let ground_y = rect.bottom() - 25.0;
        let cab_x = rect.left() + 220.0;

        let col_cab = egui::Color32::from_rgb(120, 80, 50);
        let col_screen = egui::Color32::from_rgb(60, 120, 200);
        let col_player = egui::Color32::from_rgb(80, 180, 80);
        let col_dim = egui::Color32::from_rgb(200, 60, 60);
        let col_ground = egui::Color32::GRAY;
        let col_handle = egui::Color32::from_rgb(255, 200, 0);

        // Ground
        painter.line_segment(
            [
                egui::pos2(rect.left() + 10.0, ground_y),
                egui::pos2(rect.right() - 10.0, ground_y),
            ],
            egui::Stroke::new(2.0, col_ground),
        );
        painter.text(
            egui::pos2(rect.right() - 30.0, ground_y + 8.0),
            egui::Align2::CENTER_CENTER,
            &t!("cabinet_ground"),
            egui::FontId::proportional(10.0),
            col_ground,
        );

        let lockbar_y = ground_y - self.lockbar_height * scale;
        let font_label = egui::FontId::proportional(12.0);
        let font_dim = egui::FontId::proportional(11.0);

        // Screen
        let screen_len_px = 150.0;
        let incl_rad = self.screen_inclination.to_radians();
        let screen_end_x = cab_x + screen_len_px * incl_rad.cos();
        let screen_end_y = lockbar_y - screen_len_px * incl_rad.sin();

        // Cabinet legs
        painter.line_segment(
            [egui::pos2(cab_x, ground_y), egui::pos2(cab_x, lockbar_y)],
            egui::Stroke::new(3.0, col_cab),
        );
        painter.line_segment(
            [
                egui::pos2(screen_end_x, ground_y),
                egui::pos2(screen_end_x, screen_end_y),
            ],
            egui::Stroke::new(3.0, col_cab),
        );

        // Lockbar
        painter.line_segment(
            [
                egui::pos2(cab_x - 15.0, lockbar_y),
                egui::pos2(cab_x + 15.0, lockbar_y),
            ],
            egui::Stroke::new(5.0, col_cab),
        );
        painter.text(
            egui::pos2(cab_x, lockbar_y + 12.0),
            egui::Align2::CENTER_TOP,
            "Lockbar",
            font_label.clone(),
            col_cab,
        );

        // Playfield screen
        painter.line_segment(
            [
                egui::pos2(cab_x, lockbar_y),
                egui::pos2(screen_end_x, screen_end_y),
            ],
            egui::Stroke::new(6.0, col_screen),
        );
        painter.text(
            egui::pos2(
                (cab_x + screen_end_x) / 2.0,
                (lockbar_y + screen_end_y) / 2.0 - 14.0,
            ),
            egui::Align2::CENTER_CENTER,
            "Playfield",
            font_label.clone(),
            col_screen,
        );

        // Backglass
        let bg_height = 80.0;
        painter.line_segment(
            [
                egui::pos2(screen_end_x, screen_end_y),
                egui::pos2(screen_end_x, screen_end_y - bg_height),
            ],
            egui::Stroke::new(4.0, col_screen.linear_multiply(0.6)),
        );
        painter.text(
            egui::pos2(screen_end_x + 8.0, screen_end_y - bg_height / 2.0),
            egui::Align2::LEFT_CENTER,
            "BG",
            font_label,
            col_screen,
        );

        // Player stick figure
        let player_base_x = cab_x - (-self.player_y) * scale;
        let player_feet_y = ground_y;
        let player_head_y = ground_y - self.player_height * scale;
        let player_hip_y = ground_y - self.player_height * scale * 0.45;
        let player_shoulder_y = ground_y - self.player_height * scale * 0.72;
        let player_neck_y = ground_y - self.player_height * scale * 0.82;
        let head_radius = 10.0;
        let head_center_y = player_head_y + head_radius;
        let leg_spread = 14.0;
        let stroke = egui::Stroke::new(3.0, col_player);

        // Legs
        painter.line_segment(
            [
                egui::pos2(player_base_x + leg_spread, player_feet_y),
                egui::pos2(player_base_x + 2.0, player_hip_y),
            ],
            stroke,
        );
        painter.line_segment(
            [
                egui::pos2(player_base_x - leg_spread, player_feet_y),
                egui::pos2(player_base_x - 2.0, player_hip_y),
            ],
            stroke,
        );
        // Torso
        painter.line_segment(
            [
                egui::pos2(player_base_x, player_hip_y),
                egui::pos2(player_base_x + 3.0, player_neck_y),
            ],
            stroke,
        );
        // Head + eye
        painter.circle_filled(
            egui::pos2(player_base_x + 3.0, head_center_y),
            head_radius,
            col_player,
        );
        painter.circle_filled(
            egui::pos2(player_base_x + 7.0, head_center_y - 2.0),
            2.0,
            egui::Color32::WHITE,
        );
        // Arms
        painter.line_segment(
            [
                egui::pos2(player_base_x + 3.0, player_shoulder_y),
                egui::pos2(player_base_x + 20.0, player_shoulder_y + 15.0),
            ],
            stroke,
        );

        // Dimension arrows
        let arrow_x = cab_x + 50.0;
        painter.line_segment(
            [
                egui::pos2(arrow_x, ground_y),
                egui::pos2(arrow_x, lockbar_y),
            ],
            egui::Stroke::new(1.5, col_dim),
        );
        painter.text(
            egui::pos2(arrow_x + 5.0, (ground_y + lockbar_y) / 2.0),
            egui::Align2::LEFT_CENTER,
            format!("{:.0} cm", self.lockbar_height),
            font_dim.clone(),
            col_dim,
        );

        let parrow_x = player_base_x - 25.0;
        painter.line_segment(
            [
                egui::pos2(parrow_x, player_feet_y),
                egui::pos2(parrow_x, player_head_y),
            ],
            egui::Stroke::new(1.5, col_player),
        );
        painter.text(
            egui::pos2(parrow_x - 5.0, (player_feet_y + player_head_y) / 2.0),
            egui::Align2::RIGHT_CENTER,
            format!("{:.0} cm", self.player_height),
            font_dim.clone(),
            col_player,
        );

        painter.line_segment(
            [
                egui::pos2(player_base_x, lockbar_y + 12.0),
                egui::pos2(cab_x, lockbar_y + 12.0),
            ],
            egui::Stroke::new(1.0, col_dim),
        );
        painter.text(
            egui::pos2((player_base_x + cab_x) / 2.0, lockbar_y + 24.0),
            egui::Align2::CENTER_CENTER,
            format!("Y={:.0} cm", self.player_y),
            font_dim.clone(),
            col_dim,
        );

        if self.screen_inclination.abs() > 0.5 {
            painter.text(
                egui::pos2(cab_x + 30.0, lockbar_y - 12.0),
                egui::Align2::LEFT_CENTER,
                format!("{:.0} deg", self.screen_inclination),
                font_dim,
                col_screen,
            );
        }

        // Drag handles
        let handle_radius = 6.0;
        let h_lockbar = egui::pos2(cab_x, lockbar_y);
        let h_head = egui::pos2(player_base_x, player_head_y);
        let h_waist = egui::pos2(player_base_x, player_hip_y);
        let h_screen = egui::pos2(screen_end_x, screen_end_y);
        painter.circle_filled(h_lockbar, handle_radius, col_handle);
        painter.circle_filled(h_head, handle_radius, col_handle);
        painter.circle_filled(h_waist, handle_radius, col_handle);
        painter.circle_filled(h_screen, handle_radius, col_handle);

        if response.dragged()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let dist = |p: egui::Pos2| ((pos.x - p.x).powi(2) + (pos.y - p.y).powi(2)).sqrt();
            if dist(h_lockbar) < 30.0 {
                self.lockbar_height = ((ground_y - pos.y) / scale).clamp(0.0, 250.0);
            } else if dist(h_head) < 30.0 {
                self.player_height = ((ground_y - pos.y) / scale).clamp(75.0, 250.0);
            } else if dist(h_waist) < 30.0 {
                self.player_y = (-(cab_x - pos.x) / scale).clamp(-70.0, 30.0);
            } else if dist(h_screen) < 30.0 {
                let dx = pos.x - cab_x;
                let dy = lockbar_y - pos.y;
                self.screen_inclination = dy.atan2(dx).to_degrees().clamp(-30.0, 30.0);
            }
        }

        self.player_z =
            eye_height_after_edit(self.player_z, self.player_height, self.lockbar_height);
    }

    /// Render the cabinet dimension values panel (right side of the diagram).
    fn render_cabinet_values(&mut self, ui: &mut egui::Ui) {
        ui.vertical(|ui| {
            ui.add_space(8.0);
            ui.strong(t!("cabinet_values"));
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                ui.label(t!("cabinet_lockbar_width"));
                help_marker(ui, &t!("screens_cab_lockbar_width_hint"));
            });
            ui.add(
                egui::DragValue::new(&mut self.lockbar_width)
                    .range(10.0..=150.0)
                    .speed(1.0)
                    .suffix(" cm"),
            );
            ui.add_space(4.0);

            ui.horizontal(|ui| {
                ui.label(t!("cabinet_lockbar_height"));
                help_marker(ui, &t!("screens_cab_lockbar_height_hint"));
            });
            ui.add(
                egui::DragValue::new(&mut self.lockbar_height)
                    .range(0.0..=250.0)
                    .speed(1.0)
                    .suffix(" cm"),
            );
            ui.add_space(4.0);

            ui.horizontal(|ui| {
                ui.label(t!("cabinet_screen_inclination"));
                help_marker(ui, &t!("screens_cab_inclination_hint"));
            });
            ui.add(
                egui::DragValue::new(&mut self.screen_inclination)
                    .range(-30.0..=30.0)
                    .speed(0.5)
                    .suffix(" deg"),
            );
            ui.add_space(4.0);

            ui.horizontal(|ui| {
                ui.label(t!("cabinet_player_height"));
                help_marker(ui, &t!("screens_cab_player_height_hint"));
            });
            ui.add(
                egui::DragValue::new(&mut self.player_height)
                    .range(75.0..=250.0)
                    .speed(1.0)
                    .suffix(" cm"),
            );
            ui.add_space(4.0);

            ui.horizontal(|ui| {
                ui.label(t!("cabinet_player_distance"));
                help_marker(ui, &t!("screens_cab_player_distance_hint"));
            });
            ui.add(
                egui::DragValue::new(&mut self.player_y)
                    .range(-70.0..=30.0)
                    .speed(1.0)
                    .suffix(" cm"),
            );
            ui.add_space(4.0);

            ui.horizontal(|ui| {
                ui.label(t!("cabinet_player_offset"));
                help_marker(ui, &t!("screens_cab_player_offset_hint"));
            });
            ui.add(
                egui::DragValue::new(&mut self.player_x)
                    .range(-30.0..=30.0)
                    .speed(1.0)
                    .suffix(" cm"),
            );
            ui.add_space(12.0);

            ui.separator();
            ui.label(t!(
                "cabinet_eye_height",
                value = format!("{:.0}", self.player_z)
            ));
            ui.label(t!("cabinet_eye_formula"));
            // Said only when the two heights ask for more, or less, than VPX takes
            let raw = raw_eye_height(self.player_height, self.lockbar_height);
            if !(EYE_HEIGHT_MIN..=EYE_HEIGHT_MAX).contains(&raw) {
                ui.colored_label(
                    theme::pal(ui.ctx()).warning,
                    t!(
                        "cabinet_eye_limit",
                        min = format!("{EYE_HEIGHT_MIN:.0}"),
                        max = format!("{EYE_HEIGHT_MAX:.0}")
                    ),
                );
            }
        });
    }
}

impl App {
    /// The ZeDMD line under the external DMD box: what is known, and a
    /// button that looks for one on USB and on the local network.
    fn zedmd_search_ui(&mut self, ui: &mut egui::Ui) {
        if let Some(rx) = &self.zedmd_search {
            match rx.try_recv() {
                Ok(found) => {
                    if let Some(f) = &found {
                        self.zedmd_link = Some(f.link.clone());
                    }
                    self.zedmd_search_result = Some(found);
                    self.zedmd_search = None;
                }
                Err(crossbeam_channel::TryRecvError::Disconnected) => {
                    self.zedmd_search_result = Some(None);
                    self.zedmd_search = None;
                }
                Err(crossbeam_channel::TryRecvError::Empty) => {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(200));
                }
            }
        }
        ui.horizontal(|ui| {
            ui.add_space(24.0);
            let searching = self.zedmd_search.is_some();
            if ui
                .add_enabled(!searching, egui::Button::new(t!("screens_zedmd_search")))
                .on_hover_text(t!("screens_zedmd_search_hint"))
                .clicked()
            {
                let known = self.config.get("Plugin.DMDUtil", "ZeDMDWiFiAddr");
                let (tx, rx) = crossbeam_channel::bounded(1);
                let _ = std::thread::Builder::new()
                    .name("zedmd-search".into())
                    .spawn(move || {
                        let _ = tx.send(crate::zedmd_link::find(known.as_deref()));
                    });
                self.zedmd_search = Some(rx);
            }
            if searching {
                ui.spinner();
                ui.label(t!("screens_zedmd_searching"));
            } else if let Some(None) = &self.zedmd_search_result {
                ui.label(t!("screens_zedmd_none"));
            } else if let Some(link) = &self.zedmd_link {
                let place = match link {
                    crate::zedmd_link::Link::Usb => "USB".to_string(),
                    crate::zedmd_link::Link::Wifi(host) => host.clone(),
                };
                let detail = match &self.zedmd_search_result {
                    Some(Some(crate::zedmd_link::Found {
                        size: Some((w, h)),
                        firmware: Some(fw),
                        ..
                    })) => format!(" — {w}×{h}, firmware {fw}"),
                    _ => String::new(),
                };
                ui.label(format!(
                    "{}{detail}",
                    t!("screens_zedmd_found", place = place)
                ));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_eye_height_stays_inside_what_vpx_takes() {
        // VPX's default setup: 167 cm at a lockbar 85 cm high
        assert_eq!(eye_height(167.0, 85.0), 70.0);
        // A tall player at a low lockbar, a child at a high one
        assert_eq!(eye_height(210.0, 60.0), EYE_HEIGHT_MAX);
        assert_eq!(eye_height(110.0, 95.0), EYE_HEIGHT_MIN);
        // The ends of the two controls
        assert_eq!(eye_height(250.0, 0.0), 100.0);
        assert_eq!(eye_height(75.0, 250.0), 30.0);
    }

    #[test]
    fn an_eye_height_from_the_ini_stands_until_a_height_moves() {
        // Inside the range: shown and kept as it is
        let (z, lockbar) = (64.5_f32, 90.0_f32);
        let height = z + lockbar + EYES_BELOW_HEAD;
        assert_eq!(eye_height_after_edit(z, height, lockbar), z);

        // Outside VPX's range (set by hand, or by an older PinReady): opening
        // the page does not rewrite it
        for z in [118.0_f32, 12.0] {
            let height = z + lockbar + EYES_BELOW_HEAD;
            assert_eq!(eye_height_after_edit(z, height, lockbar), z);
            // The player height is moved by 1 cm: back inside the range
            let moved = eye_height_after_edit(z, height + 1.0, lockbar);
            assert!(
                (EYE_HEIGHT_MIN..=EYE_HEIGHT_MAX).contains(&moved),
                "{moved}"
            );
            // And it stays there on the next frames
            assert_eq!(eye_height_after_edit(moved, height + 1.0, lockbar), moved);
        }

        // A lockbar raised by 10 cm lowers the eyes by as much
        assert_eq!(eye_height_after_edit(70.0, 167.0, 95.0), 60.0);
    }
}
