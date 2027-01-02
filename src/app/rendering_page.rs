use super::*;

/// What `[Player] MaxFramerate` asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FrameLimit {
    /// -1, VPX's default: as many images as the playfield screen shows.
    Screen,
    /// 0: no limit at all.
    Unlimited,
    /// Any other value: that many images per second, 24 at least.
    Number,
}

impl FrameLimit {
    fn of(max_framerate: f32) -> Self {
        if max_framerate < 0.0 {
            Self::Screen
        } else if max_framerate == 0.0 {
            Self::Unlimited
        } else {
            Self::Number
        }
    }
}

impl App {
    pub(super) fn render_rendering_page(&mut self, ui: &mut egui::Ui) {
        theme::page_header(ui, &t!("rendering_heading"), Some(&t!("rendering_desc")));

        // Smoothness first (what decides whether a table plays well), then
        // the picture quality options, each group a card of its own.
        theme::section(
            ui,
            &t!("rendering_section_smooth"),
            Some(&t!("rendering_section_smooth_intro")),
            |ui| {
                egui::Grid::new("rendering_grid")
                    .min_col_width(230.0)
                    .spacing([16.0, 10.0])
                    .show(ui, |ui| {
                        // Sync mode — the four VPX SyncMode values.
                        ui.horizontal(|ui| {
                            theme::field_label(ui, &t!("rendering_sync"));
                            help_marker(ui, &t!("rendering_vsync_hint"));
                        });
                        let sync_label = |m: i32| match m {
                            0 => t!("rendering_sync_none").to_string(),
                            1 => t!("rendering_sync_vsync").to_string(),
                            2 => t!("rendering_sync_adaptive").to_string(),
                            _ => t!("rendering_sync_framepacing").to_string(),
                        };
                        egui::ComboBox::from_id_salt("sync_mode")
                            .selected_text(sync_label(self.sync_mode))
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.sync_mode, 0, sync_label(0))
                                    .on_hover_text(t!("rendering_sync_none_hint"));
                                ui.selectable_value(&mut self.sync_mode, 1, sync_label(1))
                                    .on_hover_text(t!("rendering_sync_vsync_hint"));
                                ui.selectable_value(&mut self.sync_mode, 2, sync_label(2))
                                    .on_hover_text(t!("rendering_sync_adaptive_hint"));
                                ui.selectable_value(&mut self.sync_mode, 3, sync_label(3))
                                    .on_hover_text(t!("rendering_sync_framepacing_hint"));
                            });
                        ui.end_row();

                        // Max framerate — auto-set from playfield refresh rate
                        ui.horizontal(|ui| {
                            theme::field_label(ui, &t!("rendering_fps_limit"));
                            help_marker(ui, &t!("rendering_fps_limit_help"));
                        });
                        let pf_refresh = self
                            .displays
                            .iter()
                            .find(|d| d.role == DisplayRole::Playfield)
                            .map(|d| d.refresh_rate)
                            .unwrap_or(60.0);
                        // The three things VPX reads in MaxFramerate. -1 is
                        // "follow the screen", shown as "Max"; 0 is "no limit";
                        // neither is ever shown as a number. The row shows the
                        // current one, then a button for each of the two others.
                        let limit = FrameLimit::of(self.max_framerate);
                        ui.horizontal(|ui| {
                            match limit {
                                FrameLimit::Screen => {
                                    theme::field_label(
                                        ui,
                                        &t!("rendering_fps_max", hz = format!("{:.0}", pf_refresh)),
                                    );
                                }
                                FrameLimit::Unlimited => {
                                    theme::field_label(ui, &t!("rendering_fps_unlimited"))
                                        .on_hover_text(t!("rendering_fps_unlimited_hint"));
                                }
                                FrameLimit::Number => {
                                    ui.add(
                                        egui::DragValue::new(&mut self.max_framerate)
                                            .range(24.0..=1000.0)
                                            .speed(1.0)
                                            .suffix(format!(" {}", t!("rendering_fps_unit"))),
                                    );
                                }
                            }
                            if limit != FrameLimit::Number
                                && ui.button(t!("rendering_fps_set_number")).clicked()
                            {
                                self.max_framerate = pf_refresh.round().max(24.0);
                            }
                            if limit != FrameLimit::Screen
                                && ui.button(t!("rendering_fps_max_button")).clicked()
                            {
                                self.max_framerate = -1.0;
                            }
                            if limit != FrameLimit::Unlimited
                                && ui
                                    .button(t!("rendering_fps_unlimited"))
                                    .on_hover_text(t!("rendering_fps_unlimited_hint"))
                                    .clicked()
                            {
                                self.max_framerate = 0.0;
                            }
                        });
                        ui.end_row();

                        // Texture compression (Player/CompressTextures): VPX's own
                        // default is on. It compresses once per table, then caches.
                        ui.horizontal(|ui| {
                            theme::field_label(ui, &t!("rendering_compress"));
                            help_marker(ui, &t!("rendering_compress_help"));
                        });
                        ui.checkbox(
                            &mut self.compress_textures,
                            t!("rendering_compress_hint").to_string(),
                        );
                        ui.end_row();

                        // FPS overlay in game (Player/ShowFPS) — recommended on, so a
                        // fresh setup can immediately judge the rendering settings.
                        ui.horizontal(|ui| {
                            theme::field_label(ui, &t!("rendering_show_fps"));
                            help_marker(ui, &t!("rendering_show_fps_help"));
                        });
                        ui.checkbox(
                            &mut self.show_fps,
                            t!("rendering_show_fps_hint").to_string(),
                        );
                        ui.end_row();
                    });
            },
        );

        theme::section(
            ui,
            &t!("rendering_section_quality"),
            Some(&t!("rendering_section_quality_intro")),
            |ui| {
                egui::Grid::new("rendering_quality_grid")
                    .min_col_width(230.0)
                    .spacing([16.0, 10.0])
                    .show(ui, |ui| {
                        // Round ball (Player/BallAntiStretch) — recommended on: keeps
                        // the ball circular by compensating the render stretch.
                        ui.horizontal(|ui| {
                            theme::field_label(ui, &t!("rendering_ball_round"));
                            help_marker(ui, &t!("rendering_ball_round_tip"));
                        });
                        ui.checkbox(
                            &mut self.ball_antistretch,
                            t!("rendering_ball_round_hint").to_string(),
                        );
                        ui.end_row();

                        // Supersampling
                        ui.horizontal(|ui| {
                            theme::field_label(ui, &t!("rendering_supersampling"));
                            help_marker(ui, &t!("rendering_aa_hint"));
                        });
                        ui.horizontal(|ui| {
                            // VPX's own range and step
                            ui.add(egui::Slider::new(&mut self.aa_factor, 0.5..=2.0).step_by(0.05));
                            let tip = if self.aa_factor < 0.8 {
                                t!("rendering_aa_perf")
                            } else if self.aa_factor <= 1.1 {
                                t!("rendering_aa_default")
                            } else if self.aa_factor <= 1.5 {
                                t!("rendering_aa_quality")
                            } else {
                                t!("rendering_aa_quality_heavy")
                            };
                            ui.label(tip.to_string());
                        });
                        ui.end_row();

                        // MSAA
                        ui.horizontal(|ui| {
                            theme::field_label(ui, &t!("rendering_msaa"));
                            help_marker(ui, &t!("rendering_msaa_hint"));
                        });
                        egui::ComboBox::from_id_salt("msaa")
                            .selected_text(match self.msaa {
                                0 => t!("rendering_msaa_off").to_string(),
                                1 => t!("rendering_msaa_4").to_string(),
                                2 => t!("rendering_msaa_6").to_string(),
                                3 => t!("rendering_msaa_8").to_string(),
                                _ => t!("rendering_msaa_off").to_string(),
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut self.msaa,
                                    0,
                                    t!("rendering_msaa_off_default").to_string(),
                                );
                                ui.selectable_value(
                                    &mut self.msaa,
                                    1,
                                    t!("rendering_msaa_4").to_string(),
                                );
                                ui.selectable_value(
                                    &mut self.msaa,
                                    2,
                                    t!("rendering_msaa_6").to_string(),
                                );
                                ui.selectable_value(
                                    &mut self.msaa,
                                    3,
                                    t!("rendering_msaa_8").to_string(),
                                );
                            });
                        ui.end_row();

                        // Post-process AA
                        ui.horizontal(|ui| {
                            theme::field_label(ui, &t!("rendering_fxaa"));
                            help_marker(ui, &t!("rendering_fxaa_hint"));
                        });
                        egui::ComboBox::from_id_salt("fxaa")
                            .selected_text(match self.fxaa {
                                0 => t!("rendering_fxaa_off").to_string(),
                                1 => t!("rendering_fxaa_fast").to_string(),
                                2 => t!("rendering_fxaa_standard").to_string(),
                                3 => t!("rendering_fxaa_quality").to_string(),
                                4 => t!("rendering_fxaa_nfaa").to_string(),
                                5 => t!("rendering_fxaa_dlaa").to_string(),
                                6 => t!("rendering_fxaa_smaa").to_string(),
                                7 => t!("rendering_fxaa_faaa").to_string(),
                                _ => t!("rendering_fxaa_off").to_string(),
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut self.fxaa,
                                    0,
                                    t!("rendering_fxaa_off").to_string(),
                                );
                                ui.selectable_value(
                                    &mut self.fxaa,
                                    1,
                                    t!("rendering_fxaa_fast").to_string(),
                                );
                                ui.selectable_value(
                                    &mut self.fxaa,
                                    2,
                                    t!("rendering_fxaa_standard").to_string(),
                                );
                                ui.selectable_value(
                                    &mut self.fxaa,
                                    3,
                                    t!("rendering_fxaa_quality").to_string(),
                                );
                                ui.selectable_value(
                                    &mut self.fxaa,
                                    4,
                                    t!("rendering_fxaa_nfaa").to_string(),
                                );
                                ui.selectable_value(
                                    &mut self.fxaa,
                                    5,
                                    t!("rendering_fxaa_dlaa").to_string(),
                                );
                                ui.selectable_value(
                                    &mut self.fxaa,
                                    6,
                                    t!("rendering_fxaa_smaa").to_string(),
                                );
                                ui.selectable_value(
                                    &mut self.fxaa,
                                    7,
                                    t!("rendering_fxaa_faaa").to_string(),
                                );
                            });
                        ui.end_row();

                        // Sharpening
                        ui.horizontal(|ui| {
                            theme::field_label(ui, &t!("rendering_sharpen"));
                            help_marker(ui, &t!("rendering_sharpen_hint"));
                        });
                        egui::ComboBox::from_id_salt("sharpen")
                            .selected_text(match self.sharpen {
                                0 => t!("rendering_sharpen_off").to_string(),
                                1 => t!("rendering_sharpen_cas").to_string(),
                                2 => t!("rendering_sharpen_bilateral").to_string(),
                                _ => t!("rendering_sharpen_off").to_string(),
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut self.sharpen,
                                    0,
                                    t!("rendering_sharpen_off").to_string(),
                                );
                                ui.selectable_value(
                                    &mut self.sharpen,
                                    1,
                                    t!("rendering_sharpen_cas").to_string(),
                                );
                                ui.selectable_value(
                                    &mut self.sharpen,
                                    2,
                                    t!("rendering_sharpen_bilateral").to_string(),
                                );
                            });
                        ui.end_row();

                        // Reflections
                        ui.horizontal(|ui| {
                            theme::field_label(ui, &t!("rendering_reflections"));
                            help_marker(ui, &t!("rendering_reflections_hint"));
                        });
                        egui::ComboBox::from_id_salt("pf_reflection")
                            .selected_text(match self.pf_reflection {
                                0 => t!("rendering_reflect_off").to_string(),
                                1 => t!("rendering_reflect_balls").to_string(),
                                2 => t!("rendering_reflect_static").to_string(),
                                3 => t!("rendering_reflect_static_balls").to_string(),
                                4 => t!("rendering_reflect_static_dynamic").to_string(),
                                5 => t!("rendering_reflect_dynamic").to_string(),
                                _ => t!("rendering_reflect_dynamic").to_string(),
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut self.pf_reflection,
                                    0,
                                    t!("rendering_reflect_off_perf").to_string(),
                                );
                                ui.selectable_value(
                                    &mut self.pf_reflection,
                                    1,
                                    t!("rendering_reflect_balls").to_string(),
                                );
                                ui.selectable_value(
                                    &mut self.pf_reflection,
                                    2,
                                    t!("rendering_reflect_static_zero").to_string(),
                                );
                                ui.selectable_value(
                                    &mut self.pf_reflection,
                                    3,
                                    t!("rendering_reflect_static_balls").to_string(),
                                );
                                ui.selectable_value(
                                    &mut self.pf_reflection,
                                    4,
                                    t!("rendering_reflect_static_dynamic").to_string(),
                                );
                                ui.selectable_value(
                                    &mut self.pf_reflection,
                                    5,
                                    t!("rendering_reflect_dynamic_default").to_string(),
                                );
                            });
                        ui.end_row();

                        // Max texture dimension
                        ui.horizontal(|ui| {
                            theme::field_label(ui, &t!("rendering_tex_size"));
                            help_marker(ui, &t!("rendering_tex_size_hint"));
                        });
                        egui::ComboBox::from_id_salt("max_tex")
                            .selected_text(self.max_tex_dim.to_string())
                            .show_ui(ui, |ui| {
                                for &size in &[512, 1024, 2048, 4096, 8192, 16384] {
                                    let label = if size == 16384 {
                                        t!("rendering_tex_default").to_string()
                                    } else {
                                        format!("{size}")
                                    };
                                    ui.selectable_value(&mut self.max_tex_dim, size, label);
                                }
                            });
                        ui.end_row();
                    });
            },
        );

        theme::section(
            ui,
            &t!("rendering_section_effects"),
            Some(&t!("rendering_section_effects_intro")),
            |ui| {
                use super::effects::AmbientOcclusion;
                egui::Grid::new("rendering_effects_grid")
                    .min_col_width(230.0)
                    .spacing([16.0, 10.0])
                    .show(ui, |ui| {
                        // Ambient occlusion
                        ui.horizontal(|ui| {
                            theme::field_label(ui, &t!("rendering_ao"));
                            help_marker(ui, &t!("rendering_ao_help"));
                        });
                        let ao_label = |ao: AmbientOcclusion| match ao {
                            AmbientOcclusion::Off => t!("rendering_ao_off").to_string(),
                            AmbientOcclusion::Fixed => t!("rendering_ao_static").to_string(),
                            AmbientOcclusion::Moving => t!("rendering_ao_dynamic").to_string(),
                        };
                        egui::ComboBox::from_id_salt("ambient_occlusion")
                            .selected_text(ao_label(self.effects.ao))
                            .show_ui(ui, |ui| {
                                for ao in [
                                    AmbientOcclusion::Off,
                                    AmbientOcclusion::Fixed,
                                    AmbientOcclusion::Moving,
                                ] {
                                    ui.selectable_value(&mut self.effects.ao, ao, ao_label(ao));
                                }
                            });
                        ui.end_row();

                        // Plain on/off effects: label, explanation, then the
                        // recommendation beside the box.
                        let toggle = |ui: &mut egui::Ui,
                                      value: &mut bool,
                                      label: String,
                                      help: String,
                                      hint: String| {
                            ui.horizontal(|ui| {
                                theme::field_label(ui, &label);
                                help_marker(ui, &help);
                            });
                            ui.checkbox(value, hint);
                            ui.end_row();
                        };
                        toggle(
                            ui,
                            &mut self.effects.bloom,
                            t!("rendering_bloom").to_string(),
                            t!("rendering_bloom_help").to_string(),
                            t!("rendering_bloom_hint").to_string(),
                        );
                        toggle(
                            ui,
                            &mut self.effects.motion_blur,
                            t!("rendering_motionblur").to_string(),
                            t!("rendering_motionblur_help").to_string(),
                            t!("rendering_motionblur_hint").to_string(),
                        );
                        toggle(
                            ui,
                            &mut self.effects.anisotropic,
                            t!("rendering_aniso").to_string(),
                            t!("rendering_aniso_help").to_string(),
                            t!("rendering_aniso_hint").to_string(),
                        );
                        toggle(
                            ui,
                            &mut self.effects.screen_reflections,
                            t!("rendering_ssr").to_string(),
                            t!("rendering_ssr_help").to_string(),
                            t!("rendering_ssr_hint").to_string(),
                        );

                        // Images prepared in advance
                        ui.horizontal(|ui| {
                            theme::field_label(ui, &t!("rendering_prerender"));
                            help_marker(ui, &t!("rendering_prerender_help"));
                        });
                        ui.horizontal(|ui| {
                            ui.add(egui::Slider::new(
                                &mut self.effects.prerendered_frames,
                                1..=3,
                            ));
                            ui.label(t!("rendering_prerender_hint").to_string());
                        });
                        ui.end_row();

                        // Detail of balls and ramps
                        ui.horizontal(|ui| {
                            theme::field_label(ui, &t!("rendering_detail"));
                            help_marker(ui, &t!("rendering_detail_help"));
                        });
                        ui.horizontal(|ui| {
                            ui.add(egui::Slider::new(&mut self.effects.detail, 1..=10));
                            ui.label(t!("rendering_detail_hint").to_string());
                        });
                        ui.end_row();
                    });
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frame_limit_reads_the_three_meanings_of_vpx() {
        assert_eq!(FrameLimit::of(-1.0), FrameLimit::Screen);
        // 0 is "no limit": it must not be shown, and clamped, as a number
        assert_eq!(FrameLimit::of(0.0), FrameLimit::Unlimited);
        assert_eq!(FrameLimit::of(24.0), FrameLimit::Number);
        assert_eq!(FrameLimit::of(144.0), FrameLimit::Number);
    }
}
