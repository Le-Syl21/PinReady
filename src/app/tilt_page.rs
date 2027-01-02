use super::*;
use crate::tilt::SENSOR_RANGES_G;

const NOTICE_AMBER_TILT: egui::Color32 = egui::Color32::from_rgb(255, 200, 80);
const RING_TILT: egui::Color32 = egui::Color32::from_rgb(255, 120, 120);
/// The virtual pendulum's marker: cool, so it never reads as a ring or the laser.
const PLUMB_DOT: egui::Color32 = egui::Color32::from_rgb(70, 170, 255);
const RING_INTENT: egui::Color32 = egui::Color32::from_rgb(230, 160, 60);
const RING_DEADZONE: egui::Color32 = egui::Color32::from_rgb(80, 200, 80);
/// The sensor pinned at its own ceiling — not a level, a loss of information.
const RING_CLIPPED: egui::Color32 = egui::Color32::from_rgb(255, 210, 60);

/// How long a clipping mark stays on screen. A nudge is over in milliseconds,
/// long before anyone looks up from the cabinet.
const CLIP_MARK_LIFE: std::time::Duration = std::time::Duration::from_secs(4);

/// How many marks to keep. Enough to show where a shove saturates, few enough
/// that a violent session does not paint the whole rim.
const CLIP_MARKS_KEPT: usize = 24;

/// One place, and one moment, where the sensor ran out of range.
pub struct ClipMark {
    at: egui::Pos2,
    seen: std::time::Instant,
}
const STRENGTH_RED: egui::Color32 = egui::Color32::from_rgb(235, 90, 90);

/// The nudge chain as VPX computes it, one block per sensor type (see
/// `NudgeIntentHandler.cpp`, `CabinetNudgeSensor.cpp`, `GamepadNudge.cpp`).
/// Not translated: the symbols are the ones of the source.
const MATH_INTENT: &str = "\
v = ( 4/3 · S · ax ,  min(S · ay, 0) )          S = Strength
a peak counts if ‖v‖ > 1 m/s², unless it is not above the last
  peak and comes less than 300 ms after it
impulse  a(t) = A · ½ · (1 − cos(2π·t / 25 ms)),  A = ‖v‖ at the peak
         ΔV = A · 12.5 ms
delay    = 24 ms (soft knock) … 8 ms (A ≥ 6.86 m/s²)";

const MATH_CABINET: &str = "\
a_cabinet = S · a_sensor (lightly smoothed) · (m_cab / 113 kg)
            m_cab = CabWeight, 113 kg when left empty
no threshold, no peak detection: both directions on both axes";

const MATH_GAMEPAD: &str = "\
a = S · stick · 6.86 m/s²                       stick: −1 … +1 per axis
v = ( a_x ,  min(a_y, 0) )                      (no 4/3)
then as the Intent Sensor: a peak counts if ‖v‖ > 1 m/s²
  (about 15 % of the stick's travel at S = 1)
the 300 ms rule does not apply; the stick is read every 16 ms,
delay = 48 ms (soft) … 16 ms (A ≥ 6.86 m/s²)";

const MATH_COMMON: &str = "\
cabinet (spring + damper, 113 kg):   X 4.5 Hz, ζ 0.04    Y 4.3 Hz, ζ 0.055
plumb (10 cm rod):  θ'' = −(g/L)·θ − a_cabinet/L − d(θ')
                    f = √(g/L) / 2π ≈ 1.6 Hz
                    d = D · (1.25 + 0.75·|θ'|),  D = PlumbDamping (0.2)
TILT when θ > PlumbThresholdAngle              (4° … 0.15°)
sustained push:   tan θ = a / g                (4° = 0.69 m/s²)
one 25 ms knock:  θ_max ≈ ΔV / √(g·L)          (≈ 5.5 m/s² for 4°;
                  the cabinet's spring raises it to ≈ 9.5 m/s²)";

impl App {
    /// The visual nudge follows the display mode chosen on the first page
    /// (none in cabinet mode: the cabinet really moves, shaking the picture
    /// too would double it; VPX's 100 % otherwise), until the user moves the
    /// slider themselves. Taken from the mode in memory, not from the ini,
    /// which does not have it yet on a first run. Only the other mode's
    /// default is replaced: a value set by hand elsewhere (50 %, 10 %) stays.
    pub(super) fn sync_visual_nudge(&mut self) {
        self.tilt.visual_nudge_pct = crate::tilt::visual_nudge_for_mode(
            self.tilt.visual_nudge_pct,
            self.view_mode == 1,
            self.visual_nudge_set,
        );
    }

    /// Keep the dial's rings in step with the sliders. Placing them runs the
    /// cabinet physics a few dozen times — cheap, but not per-frame cheap.
    fn refresh_tilt_rings(&mut self) {
        let key = self.tilt.rings_key();
        if key != self.tilt_rings_key {
            self.tilt_rings = self.tilt.rings();
            self.tilt_rings_key = key;
        }
    }

    pub(super) fn render_tilt_page(&mut self, ui: &mut egui::Ui) {
        self.sync_visual_nudge();
        theme::page_header(ui, &t!("tilt_heading"), Some(&t!("tilt_desc")));

        // Request repaint for live accelerometer data
        ui.ctx().request_repaint();

        // --- Nudge section ---
        theme::section(ui, &t!("tilt_nudge"), Some(&t!("tilt_nudge_intro")), |ui| {
            // Sensor range — read from the board, not asked. The firmware knows it
            // (Pinscape config variable 4) and the user generally does not, so the
            // detected value is adopted and the choice stays available for boards
            // that will not answer.
            if let Some(rx) = &self.pinscape_cfg_rx
                && let Ok(cfg) = rx.try_recv()
            {
                self.pinscape_cfg_rx = None;
                if let Some(range) = cfg.and_then(|c| c.accel_range_g) {
                    self.tilt.nudge_range_g = range;
                }
                self.pinscape_cfg = cfg;
            }
            let detected_range = self.pinscape_cfg.and_then(|c| c.accel_range_g);
            self.refresh_tilt_rings();

            ui.horizontal(|ui| {
                ui.label(t!("tilt_range"));
                help_marker(ui, &t!("tilt_range_help"));
            });
            ui.horizontal(|ui| {
                for range in SENSOR_RANGES_G {
                    let selected = (self.tilt.nudge_range_g - range).abs() < 0.01;
                    if ui
                        .selectable_label(selected, format!("{range:.0} G"))
                        .clicked()
                    {
                        self.tilt.nudge_range_g = range;
                    }
                }
            });
            match detected_range {
                Some(detected) if (detected - self.tilt.nudge_range_g).abs() < 0.01 => {
                    ui.label(
                        egui::RichText::new(t!(
                            "tilt_range_matches",
                            range = format!("{detected:.0}")
                        ))
                        .color(egui::Color32::from_rgb(120, 200, 120)),
                    );
                }
                // A range that disagrees with the firmware is the single most
                // damaging setting on this page: it is a unit conversion, so it
                // scales nudge and tilt together, and nothing downstream can undo
                // it. Name the factor — that is what makes the symptom
                // recognisable.
                Some(detected) => {
                    let factor = self.tilt.nudge_range_g / detected;
                    ui.colored_label(
                        egui::Color32::from_rgb(255, 140, 60),
                        t!(
                            if factor > 1.0 {
                                "tilt_range_mismatch_high"
                            } else {
                                "tilt_range_mismatch_low"
                            },
                            detected = format!("{detected:.0}"),
                            chosen = format!("{:.0}", self.tilt.nudge_range_g),
                            factor = if factor > 1.0 {
                                format!("×{factor:.0}")
                            } else {
                                format!("÷{:.0}", 1.0 / factor)
                            }
                        ),
                    );
                    if ui
                        .button(t!("tilt_range_adopt", range = format!("{detected:.0}")))
                        .clicked()
                    {
                        self.tilt.nudge_range_g = detected;
                    }
                }
                None => {
                    // Naming the board that stayed silent beats implying there is
                    // none.
                    ui.label(
                        egui::RichText::new(match self.pinscape_cfg.map(|c| c.board) {
                            Some(board) => t!(
                                "tilt_range_unsupported",
                                board = match board {
                                    crate::pinscape_config::Board::Kl25z => "Pinscape KL25Z",
                                    crate::pinscape_config::Board::Pico => "Pinscape Pico",
                                    crate::pinscape_config::Board::Opaque(name) => name,
                                }
                            ),
                            None => t!("tilt_range_unknown"),
                        })
                        .weak(),
                    );
                }
            }
            // How the board is fitted. Not a setting — the firmware rotates its
            // readings into cabinet axes itself, so nothing here is written to the
            // ini. It is shown because a board declared one way and screwed down
            // another mirrors the nudge, and no other screen would ever say so.
            if let Some(key) = self.pinscape_cfg.and_then(|c| c.orientation_key()) {
                ui.label(egui::RichText::new(t!("tilt_orientation", side = t!(key))).weak());
            }
            self.render_range_tables(ui);
            ui.add_space(8.0);

            // Strength — in practice the only setting worth touching once the
            // range is read off the board, so it is the one that stands out.
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(t!("tilt_sensitivity"))
                        .strong()
                        .color(STRENGTH_RED),
                );
                help_marker(ui, &t!("tilt_sensitivity_help"));
            });
            ui.scope(|ui| {
                let visuals = &mut ui.style_mut().visuals;
                visuals.selection.bg_fill = STRENGTH_RED;
                visuals.widgets.inactive.fg_stroke.color = STRENGTH_RED;
                ui.add_sized(
                    [ui.available_width(), 24.0],
                    egui::Slider::new(&mut self.tilt.nudge_scale_pct, 0.0..=200.0)
                        .custom_formatter(|v, _| format!("{v:.0}%")),
                );
            });
            ui.add_space(4.0);

            ui.horizontal(|ui| {
                ui.label(t!("tilt_deadzone"));
                help_marker(ui, &t!("tilt_deadzone_help"));
            });
            let full_scale = self.tilt.full_scale_ms2();
            ui.add_sized(
                [ui.available_width(), 24.0],
                // VPX caps this at 0.3 of the axis range ("relative amount of
                // the axis range to nullify to avoid noise at rest position"), so
                // offering more would write values its own UI cannot show. The
                // m/s² is not decoration: this is the one setting whose real
                // effect changes with the sensor range.
                egui::Slider::new(&mut self.tilt.nudge_deadzone_pct, 0.0..=30.0).custom_formatter(
                    move |v, _| format!("{v:.0}% ({:.2} m/s²)", (v as f32 / 100.0) * full_scale),
                ),
            );
            ui.add_space(8.0);

            ui.add_enabled_ui(false, |ui| {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    // Peak of |x|,|y| since entering the page, as a share of full
                    // scale: a shake that never passes ~20 % means the board is
                    // set wider than the cabinet ever exercises. It doubles as a
                    // presence test — an axis that never leaves zero is either
                    // unmapped or has nothing wired to it, and telling that apart
                    // from "badly scaled" is the first question to answer.
                    let peak = self.accel_x.abs().max(self.accel_y.abs());
                    self.nudge_peak = self.nudge_peak.max(peak);
                    ui.label(if self.nudge_peak > 0.004 {
                        egui::RichText::new(t!("tilt_accel_present"))
                            .color(egui::Color32::from_rgb(120, 200, 120))
                    } else {
                        egui::RichText::new(t!("tilt_accel_absent")).color(NOTICE_AMBER_TILT)
                    });
                    ui.label(
                        egui::RichText::new(t!(
                            "tilt_peak",
                            pct = format!("{:.0}", self.nudge_peak * 100.0),
                            accel = format!("{:.2}", self.nudge_peak * self.tilt.full_scale_ms2())
                        ))
                        .weak(),
                    );
                });
            });
            if ui.small_button(t!("tilt_peak_reset")).clicked() {
                self.nudge_peak = 0.0;
            }
            ui.add_space(8.0);

            // What the three modes actually mean, and in what order the filters
            // apply — none of which VPX documents, and all of which decides
            // whether a nudge reaches the ball.
            ui.collapsing(t!("tilt_modes_title"), |ui| {
                ui.label(t!("tilt_modes_gamepad"));
                ui.add_space(4.0);
                ui.label(t!("tilt_modes_intent"));
                ui.add_space(4.0);
                ui.label(t!("tilt_modes_cabinet"));
                ui.add_space(8.0);
                ui.label(egui::RichText::new(t!("tilt_modes_chain")).strong());
                ui.label(t!("tilt_modes_chain_detail"));
            });
            ui.add_space(6.0);

            // Nudge sensor type (VPX new sensor schema: Mapping.Nudge0.Type).
            let sensor_types = [
                (0_i32, t!("tilt_nudge_type_game")),
                (1, t!("tilt_nudge_type_intent")),
                (2, t!("tilt_nudge_type_cabinet")),
            ];
            ui.horizontal(|ui| {
                ui.label(t!("tilt_nudge_type"));
                help_marker(ui, &t!("tilt_nudge_type_help"));
            });
            let selected = sensor_types
                .iter()
                .find(|(v, _)| *v == self.tilt.nudge_sensor_type)
                .map(|(_, l)| l.clone())
                .unwrap_or_default();
            egui::ComboBox::from_id_salt("nudge_sensor_type")
                .selected_text(selected)
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    for (val, label) in &sensor_types {
                        ui.selectable_value(&mut self.tilt.nudge_sensor_type, *val, label.clone());
                    }
                });
        });

        // --- Virtual plumb: recommended, and on by default ---
        theme::section(
            ui,
            &t!("tilt_plumb_section"),
            Some(&t!("tilt_plumb_intro")),
            |ui| {
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.tilt.plumb_enabled, t!("tilt_plumb_toggle"));
                    ui.label(
                        egui::RichText::new(t!("tilt_plumb_recommended"))
                            .color(egui::Color32::from_rgb(120, 200, 120))
                            .strong(),
                    );
                });
                ui.label(egui::RichText::new(t!("tilt_plumb_help")).weak());
                if !self.tilt.plumb_enabled {
                    ui.add_space(4.0);
                    ui.colored_label(theme::pal(ui.ctx()).warning, t!("tilt_plumb_off_warning"));
                }
                // PlumbOverlay (VPX 10.9): the plumb can tilt the table
                // without being drawn. Nothing to draw without a plumb.
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add_enabled(
                        self.tilt.plumb_enabled,
                        egui::Checkbox::new(
                            &mut self.tilt.plumb_overlay,
                            t!("tilt_plumb_overlay").to_string(),
                        ),
                    );
                    help_marker(ui, &t!("tilt_plumb_overlay_help"));
                });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label(t!("tilt_visual_label"));
                    help_marker(ui, &t!("tilt_visual_help"));
                });
                let r = ui.add_sized(
                    [ui.available_width(), 24.0],
                    egui::Slider::new(&mut self.tilt.visual_nudge_pct, 0.0..=200.0)
                        .custom_formatter(|v, _| format!("{v:.0}%")),
                );
                if r.changed() && !self.visual_nudge_set {
                    self.visual_nudge_set = true;
                    let _ = self.db.set_config(super::KEY_VISUAL_NUDGE_SET, "1");
                }
            },
        );

        // --- Tilt section ---
        theme::section(
            ui,
            &t!("tilt_section"),
            Some(&t!("tilt_section_intro")),
            |ui| {
                ui.horizontal(|ui| {
                    ui.label(t!("tilt_threshold"));
                    help_marker(ui, &t!("tilt_threshold_help"));
                });
                ui.add_sized(
                    [ui.available_width(), 24.0],
                    // The percentage is ours; the degrees are what VPX stores and
                    // what its own UI shows, so print both rather than make anyone
                    // convert between the two.
                    egui::Slider::new(&mut self.tilt.tilt_sensitivity_pct, 0.0..=100.0)
                        .custom_formatter(|v, _| {
                            format!(
                                "{v:.0}% ({:.2}°)",
                                crate::tilt::TiltConfig::threshold_angle(v as f32)
                            )
                        }),
                );
                // The scale runs backwards from the angle it writes, so label both
                // ends rather than leave anyone to work out which way is which.
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(t!("tilt_threshold_low")).weak().small());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(t!("tilt_threshold_high"))
                                .weak()
                                .small(),
                        );
                    });
                });
                ui.add_space(6.0);

                self.refresh_tilt_rings();
                // Comparable at last: both are accelerations now, so this says
                // something true. The old version compared a dead-zone percentage
                // against a sensitivity percentage — two different scales, and the
                // warning fired on settings that worked perfectly.
                if self.tilt_rings.deadzone >= self.tilt_rings.tilt {
                    ui.colored_label(theme::pal(ui.ctx()).warning, t!("tilt_deadzone_warning"));
                }
                self.render_out_of_reach_notice(ui);
                ui.add_space(4.0);

                self.render_tilt_dial(ui);
            },
        );
    }

    /// Warn — and offer the two ways out — when the configured tilt threshold
    /// needs a harder shove than the sensor can report. Raising the range is
    /// the honest fix and costs nothing; Strength only compensates.
    fn render_out_of_reach_notice(&mut self, ui: &mut egui::Ui) {
        if !self.tilt_rings.tilt_out_of_reach() {
            return;
        }
        // A range is a fact about the board. When the board has told us its own,
        // offering a wider one would only make VPX over-read every shake.
        let board_known = self.pinscape_cfg.and_then(|c| c.accel_range_g).is_some();
        let wider = SENSOR_RANGES_G
            .iter()
            .copied()
            .find(|r| !board_known && *r > self.tilt.nudge_range_g && self.reach_covers(*r));
        egui::Frame::group(ui.style())
            .fill(egui::Color32::from_rgb(70, 45, 20))
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new(t!(
                        "tilt_unreachable",
                        range = format!("{:.0}", self.tilt.nudge_range_g),
                        angle = format!("{:.2}", self.tilt.threshold_deg())
                    ))
                    .color(NOTICE_AMBER_TILT)
                    .strong(),
                );
                if let Some(range) = wider {
                    ui.label(t!("tilt_unreachable_range", range = format!("{range:.0}")));
                }
                ui.horizontal(|ui| {
                    if let Some(range) = wider
                        && ui
                            .button(t!("tilt_range_adopt", range = format!("{range:.0}")))
                            .clicked()
                    {
                        self.tilt.nudge_range_g = range;
                    }
                    if let Some(pct) = self.tilt_rings.strength_to_reach_pct
                        && ui
                            .button(t!("tilt_unreachable_strength", pct = format!("{pct:.0}")))
                            .clicked()
                    {
                        self.tilt.nudge_scale_pct = pct;
                    }
                });
            });
    }

    /// Whether a given sensor range still reaches the configured threshold.
    fn reach_covers(&self, range_g: f32) -> bool {
        SENSOR_RANGES_G
            .iter()
            .position(|r| (*r - range_g).abs() < 0.01)
            .is_some_and(|i| self.tilt_rings.reach[i].1 >= self.tilt.threshold_deg())
    }

    /// The two tables that make the range choice decidable rather than a
    /// guess: what a wrong declaration does, and what each range can reach.
    fn render_range_tables(&mut self, ui: &mut egui::Ui) {
        ui.collapsing(t!("tilt_range_tables_title"), |ui| {
            ui.label(t!("tilt_range_table_mismatch_intro"));
            ui.add_space(4.0);
            egui::Grid::new("tilt_range_mismatch")
                .striped(true)
                .show(ui, |ui| {
                    ui.label("");
                    for vpx in SENSOR_RANGES_G {
                        ui.label(egui::RichText::new(format!("VPX {vpx:.0} G")).strong());
                    }
                    ui.end_row();
                    for firmware in SENSOR_RANGES_G {
                        ui.label(
                            egui::RichText::new(t!(
                                "tilt_range_table_firmware",
                                range = format!("{firmware:.0}")
                            ))
                            .strong(),
                        );
                        for vpx in SENSOR_RANGES_G {
                            let factor = vpx / firmware;
                            ui.label(if (factor - 1.0).abs() < 0.01 {
                                egui::RichText::new(t!("tilt_range_table_exact"))
                                    .color(egui::Color32::from_rgb(120, 200, 120))
                            } else if factor > 1.0 {
                                egui::RichText::new(format!("×{factor:.0}"))
                                    .color(egui::Color32::from_rgb(255, 140, 60))
                            } else {
                                egui::RichText::new(format!("÷{:.0}", 1.0 / factor))
                                    .color(NOTICE_AMBER_TILT)
                            });
                        }
                        ui.end_row();
                    }
                });
            ui.add_space(4.0);
            ui.label(t!("tilt_range_table_mismatch_read"));
            ui.add_space(10.0);

            ui.label(t!("tilt_range_table_reach_intro"));
            ui.add_space(4.0);
            egui::Grid::new("tilt_range_reach")
                .striped(true)
                .show(ui, |ui| {
                    ui.label("");
                    ui.label(egui::RichText::new(t!("tilt_range_table_full_scale")).strong());
                    ui.label(egui::RichText::new(t!("tilt_range_table_min")).strong());
                    ui.label(egui::RichText::new(t!("tilt_range_table_max")).strong());
                    ui.end_row();
                    for (i, range) in SENSOR_RANGES_G.into_iter().enumerate() {
                        let (min, max) = self.tilt_rings.reach[i];
                        let current = (range - self.tilt.nudge_range_g).abs() < 0.01;
                        let cell = |text: String| {
                            let rich = egui::RichText::new(text);
                            if current { rich.strong() } else { rich }
                        };
                        ui.label(cell(format!("{range:.0} G")));
                        ui.label(cell(format!("{:.1} m/s²", range * crate::tilt::GRAVITY)));
                        ui.label(cell(format!("{min:.2}°")));
                        ui.label(cell(format!("{max:.2}°")));
                        ui.end_row();
                    }
                });
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(t!(
                    "tilt_range_table_reach_note",
                    pct = format!("{:.0}", self.tilt.nudge_scale_pct)
                ))
                .weak(),
            );
        });
    }

    /// The dial. Everything on it — dead zone, intent gate, tilt threshold,
    /// live reading — is drawn in one unit, acceleration as the sensor reads
    /// it, so distances on screen mean the same thing everywhere. The rim is
    /// full scale, which is the hard ceiling: a ring outside it names a
    /// setting the sensor can never satisfy.
    fn render_tilt_dial(&mut self, ui: &mut egui::Ui) {
        ui.label(t!("tilt_visualization"));
        // How to try it, then how VPX reads a knock: the rules that make a
        // shove from the front count for little and a chain of side slaps a
        // tilt, so nobody has to find out by shaking the cabinet blindly.
        ui.label(egui::RichText::new(t!("tilt_howto_test")).strong());
        egui::CollapsingHeader::new(t!("tilt_rules_title"))
            .default_open(false)
            .show(ui, |ui| {
                ui.label(t!("tilt_rules_forward"));
                ui.label(t!("tilt_rules_push_pull"));
                ui.label(t!("tilt_rules_side"));
                ui.label(t!("tilt_rules_side_why"));
                ui.label(t!("tilt_rules_gate"));
                ui.label(t!("tilt_rules_series"));
            });
        // The same rules as formulas, one block per sensor type, the selected
        // one open. The formulas are not translated: they are VPX's own.
        egui::CollapsingHeader::new(t!("tilt_math_title"))
            .default_open(false)
            .show(ui, |ui| {
                ui.label(egui::RichText::new(t!("tilt_math_caption")).weak());
                for (mode, name, formulas) in [
                    (1, "Intent Sensor", MATH_INTENT),
                    (2, "Cabinet Sensor", MATH_CABINET),
                    (0, "Game Controller", MATH_GAMEPAD),
                ] {
                    let selected = self.tilt.nudge_sensor_type == mode;
                    egui::CollapsingHeader::new(if selected {
                        format!("{name}  ●")
                    } else {
                        name.to_string()
                    })
                    .id_salt(("tilt_math", mode))
                    .default_open(selected)
                    .show(ui, |ui| {
                        ui.add(egui::Label::new(egui::RichText::new(formulas).monospace()).wrap());
                    });
                }
                ui.add_space(4.0);
                ui.label(egui::RichText::new("→ cabinet model → plumb").strong());
                ui.add(egui::Label::new(egui::RichText::new(MATH_COMMON).monospace()).wrap());
            });
        ui.add_space(4.0);
        let viz_size = egui::vec2(260.0, 260.0);
        let (rect, _response) = ui.allocate_exact_size(viz_size, egui::Sense::hover());
        let painter = ui.painter_at(rect);
        // Snap to the pixel grid: a centre landing on a half pixel smears the
        // 1px crosshair over two rows and the rings read as off-centre.
        let center = {
            use egui::emath::GuiRounding as _;
            rect.center().round_to_pixel_center(ui.pixels_per_point())
        };
        let radius = 118.0;
        let rings = self.tilt_rings;
        let to_radius = |accel: f32| radius * (accel / rings.full_scale).clamp(0.0, 1.0);

        // Rim: full scale.
        painter.circle_stroke(center, radius, egui::Stroke::new(2.0, egui::Color32::GRAY));
        for (dx, dy) in [(1.0, 0.0), (0.0, 1.0)] {
            painter.line_segment(
                [
                    center - egui::vec2(radius * dx, radius * dy),
                    center + egui::vec2(radius * dx, radius * dy),
                ],
                egui::Stroke::new(1.0, egui::Color32::DARK_GRAY),
            );
        }

        // Tilt threshold. Beyond the rim it is unreachable, so it is drawn on
        // the rim as a dashed ring rather than silently clamped — the ring has
        // to say "no shove gets here", not "shove this hard".
        if rings.tilt_out_of_reach() {
            painter.circle_stroke(
                center,
                radius - 2.0,
                egui::Stroke::new(2.0, RING_TILT.gamma_multiply(0.55)),
            );
            for step in 0..48 {
                let angle = std::f32::consts::TAU * (step as f32 + 0.25) / 48.0;
                let dir = egui::vec2(angle.cos(), angle.sin());
                painter.line_segment(
                    [center + dir * (radius - 8.0), center + dir * (radius - 2.0)],
                    egui::Stroke::new(1.5, RING_TILT),
                );
            }
        } else {
            painter.circle_stroke(
                center,
                to_radius(rings.tilt),
                egui::Stroke::new(2.0, RING_TILT),
            );
        }

        // Intent gate — fixed at 1 m/s² on the strength-scaled vector, so
        // raising Strength moves it inwards. It is not a circle: VPX scales the
        // side axis by 4/3 (so it reaches 3/4 as far as the front one), and it
        // keeps only the push on the front axis — a pull is never a nudge. Hence
        // a half ellipse, closed along the side axis.
        if let Some(intent) = rings.intent {
            let side = to_radius(intent);
            let front = to_radius(intent * 4.0 / 3.0);
            let mut points: Vec<egui::Pos2> = (0..=48)
                .map(|step| {
                    let angle = std::f32::consts::PI * step as f32 / 48.0;
                    egui::pos2(
                        center.x + side * angle.cos(),
                        center.y - front * angle.sin(),
                    )
                })
                .collect();
            points.push(points[0]);
            painter.add(egui::Shape::line(
                points,
                egui::Stroke::new(2.0, RING_INTENT),
            ));
            // Toward the player there is no edge at all: VPX zeroes whatever
            // pulls, however hard, so the same width runs on to the rim. The
            // cabinet coming back after a push lands here and counts for
            // nothing — draw it, or the empty half reads as a place where a
            // return could trigger something.
            let absorbed = egui::Rect::from_min_max(
                egui::pos2(center.x - side, center.y),
                egui::pos2(center.x + side, center.y + radius),
            );
            painter.rect_filled(
                absorbed,
                0.0,
                egui::Color32::from_rgba_unmultiplied(230, 160, 60, 38),
            );
            for x in [absorbed.min.x, absorbed.max.x] {
                painter.line_segment(
                    [egui::pos2(x, center.y), egui::pos2(x, absorbed.max.y)],
                    egui::Stroke::new(1.0, RING_INTENT.gamma_multiply(0.7)),
                );
            }
        }

        // Dead zone, innermost by nature: it gates the raw signal first.
        let deadzone_radius = to_radius(rings.deadzone);
        if deadzone_radius > 1.0 {
            painter.circle_filled(
                center,
                deadzone_radius,
                egui::Color32::from_rgba_unmultiplied(80, 200, 80, 40),
            );
            painter.circle_stroke(
                center,
                deadzone_radius,
                egui::Stroke::new(2.0, RING_DEADZONE),
            );
        }

        // The live sensor reading, thin and translucent — a laser dot that
        // shows movement everywhere, including inside the dead zone, which is
        // the one place the plumb can never show anything.
        let dot_pos = egui::pos2(
            center.x + self.accel_x.clamp(-1.05, 1.05) * radius,
            center.y + self.accel_y.clamp(-1.05, 1.05) * radius,
        );

        // The rim is the sensor's own ceiling: an axis reading its full scale
        // is a reading that was cut off there, and the board cannot say how
        // hard the real shove was. Sitting exactly on the rim and being clipped
        // by it look identical otherwise — the dot simply stops moving — so
        // clipping gets its own colour, and a mark that outlives the shove.
        let clipped = self.accel_x.abs() >= 1.0 || self.accel_y.abs() >= 1.0;
        if clipped {
            self.clip_marks.push(ClipMark {
                at: dot_pos,
                seen: std::time::Instant::now(),
            });
            if self.clip_marks.len() > CLIP_MARKS_KEPT {
                self.clip_marks.remove(0);
            }
        }

        // Marks fade out on their own: a nudge lasts a few milliseconds, far
        // less than it takes to look up from the cabinet.
        self.clip_marks
            .retain(|mark| mark.seen.elapsed() < CLIP_MARK_LIFE);
        for mark in &self.clip_marks {
            let left = 1.0 - mark.seen.elapsed().as_secs_f32() / CLIP_MARK_LIFE.as_secs_f32();
            painter.circle_stroke(
                mark.at,
                6.0,
                egui::Stroke::new(1.5, RING_CLIPPED.gamma_multiply(left.clamp(0.0, 1.0))),
            );
        }

        let laser = if clipped {
            RING_CLIPPED
        } else {
            egui::Color32::from_rgba_unmultiplied(255, 60, 60, 210)
        };
        painter.circle_filled(
            dot_pos,
            if clipped { 9.0 } else { 7.0 },
            laser.gamma_multiply(0.18),
        );
        painter.circle_filled(dot_pos, if clipped { 3.0 } else { 2.0 }, laser);

        // The virtual pendulum, the one that decides the tilt: it carries the
        // nudge chain's physics (the cabinet rings and settles, the plumb adds
        // up a series of knocks) where the laser only shows the sensor. Its
        // swing is drawn in the tilt circle's own scale, so it sits on that
        // circle exactly when VPX would tilt. It hangs on the side of the push,
        // like the laser, though the bob itself swings the other way.
        if self.tilt.plumb_enabled {
            let (dx, dy) = self.plumb.direction();
            let reach =
                (self.plumb.angle_deg() / self.tilt.threshold_deg().max(0.01)).clamp(0.0, 1.25);
            let swing = (to_radius(rings.tilt) * reach).min(radius);
            let at = egui::pos2(center.x - dx * swing, center.y - dy * swing);
            let tilting = self
                .plumb_tilt_until
                .is_some_and(|t| std::time::Instant::now() < t);
            let color = if tilting { RING_TILT } else { PLUMB_DOT };
            painter.circle_filled(at, 11.0, color.gamma_multiply(0.22));
            painter.circle_filled(at, 5.0, color);
            painter.circle_stroke(at, 5.0, egui::Stroke::new(1.5, egui::Color32::WHITE));
        }

        // A legend, because a ring nobody can name is decoration.
        ui.add_space(2.0);
        let legend =
            |ui: &mut egui::Ui, color: egui::Color32, text: String, what: Option<String>| {
                ui.horizontal(|ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                    ui.painter()
                        .circle_stroke(rect.center(), 5.0, egui::Stroke::new(2.0, color));
                    ui.label(egui::RichText::new(text).small());
                });
                if let Some(what) = what {
                    ui.label(egui::RichText::new(what).small().weak());
                }
            };
        legend(
            ui,
            egui::Color32::GRAY,
            t!(
                "tilt_legend_rim",
                accel = format!("{:.1}", rings.full_scale),
                range = format!("{:.0}", self.tilt.nudge_range_g)
            )
            .to_string(),
            None,
        );
        // Only worth a line when it has actually happened: a legend entry for
        // something nobody ever sees is noise.
        if !self.clip_marks.is_empty() {
            legend(
                ui,
                RING_CLIPPED,
                t!("tilt_legend_clipped").to_string(),
                None,
            );
        }
        legend(
            ui,
            RING_TILT,
            if rings.tilt_out_of_reach() {
                t!(
                    "tilt_legend_tilt_unreachable",
                    angle = format!("{:.2}", self.tilt.threshold_deg())
                )
                .to_string()
            } else {
                t!(
                    "tilt_legend_tilt",
                    angle = format!("{:.2}", self.tilt.threshold_deg()),
                    accel = format!("{:.1}", rings.tilt),
                    pct = format!("{:.0}", 100.0 * rings.tilt / rings.full_scale)
                )
                .to_string()
            },
            Some(t!("tilt_legend_tilt_what").to_string()),
        );
        if self.tilt.plumb_enabled {
            legend(
                ui,
                PLUMB_DOT,
                t!("tilt_legend_plumb").to_string(),
                Some(t!("tilt_legend_plumb_what").to_string()),
            );
        }
        if let Some(intent) = rings.intent {
            legend(
                ui,
                RING_INTENT,
                t!("tilt_legend_intent", accel = format!("{intent:.1}")).to_string(),
                Some(t!("tilt_legend_intent_what").to_string()),
            );
        }
        legend(
            ui,
            RING_DEADZONE,
            t!(
                "tilt_legend_deadzone",
                accel = format!("{:.2}", rings.deadzone),
                pct = format!("{:.0}", self.tilt.nudge_deadzone_pct)
            )
            .to_string(),
            Some(t!("tilt_legend_deadzone_what").to_string()),
        );

        // A banner naming what just happened. Rising is instant, falling
        // waits a second: a tilt that lasts one millisecond would otherwise
        // be gone before the eye arrives, and the point of shaking the
        // cabinet here is to see what the shake did.
        let now = std::time::Instant::now();
        let sensor_magnitude = self.accel_x.abs().max(self.accel_y.abs()) * rings.full_scale;
        let instant_state = if self.plumb_tilt_until.is_some_and(|t| now < t) {
            2
        } else if sensor_magnitude > rings.deadzone || self.nudge_sim.impulse_active() {
            // Either the raw signal cleared the dead zone, or the intent
            // detector recognised a nudge and is delivering its impulse.
            1
        } else {
            0
        };
        let calmed_down = self
            .nudge_state_since
            .is_none_or(|t| now.duration_since(t) >= std::time::Duration::from_secs(1));
        if instant_state >= self.nudge_state || calmed_down {
            self.nudge_state = instant_state;
            self.nudge_state_since = Some(now);
        }

        ui.add_space(6.0);
        let (bg, label) = match self.nudge_state {
            2 => (egui::Color32::from_rgb(200, 60, 60), t!("tilt_state_tilt")),
            1 => (
                egui::Color32::from_rgb(210, 140, 40),
                t!("tilt_state_nudge"),
            ),
            _ => (
                egui::Color32::from_rgb(70, 150, 70),
                t!("tilt_state_deadzone"),
            ),
        };
        egui::Frame::new()
            .fill(bg)
            .inner_margin(egui::Margin::symmetric(10, 6))
            .corner_radius(4)
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new(label)
                        .strong()
                        .color(egui::Color32::WHITE),
                );
            });
        ui.add_space(2.0);
        ui.label(
            egui::RichText::new(t!(
                "tilt_plumb_angle",
                angle = format!("{:.2}", self.plumb.angle_deg()),
                threshold = format!("{:.2}", self.tilt.threshold_deg())
            ))
            .weak(),
        );
    }
}
