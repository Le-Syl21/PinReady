//! The visual effects VPX lets a player turn on or off, kept apart from the
//! rest of the rendering page: each one is a plain value read from, and
//! written back to, the `[Player]` section of the ini.
//!
//! Every default below is VPX's own (10.9), so a fresh setup changes nothing
//! until someone moves a control.
//!
//! Two of them are not the same everywhere in VPX 10.9: the smoothing filter
//! (`FXAA`) and the reflections of the whole scene (`SSRefl`) default to
//! "Quality FAAA" and on for a screen, but to off in VR. VPX only makes that
//! difference while the key is unset, so those two are left unset for as
//! long as they hold VPX's default: see [`save_fxaa`] and [`Effects::save`].

use crate::config::VpxConfig;

/// VPX's labels of the `[Player] FXAA` list, in order: what a hand-written
/// ini may hold instead of the number (`VpxConfig::get_choice`).
pub const FXAA_LABELS: [&str; 8] = [
    "Disabled",
    "Fast FXAA",
    "Standard FXAA",
    "Quality FXAA",
    "Fast NFAA",
    "Standard DLAA",
    "Quality SMAA",
    "Quality FAAA",
];

/// VPX 10.9's default smoothing filter on a computer: Quality FAAA. It was
/// "Disabled" (0) before.
pub const FXAA_DEFAULT: i32 = 7;

/// The smoothing filter the ini asks for, VPX's default while it is unset.
pub fn load_fxaa(config: &VpxConfig) -> i32 {
    config
        .get_choice("Player", "FXAA", &FXAA_LABELS)
        .unwrap_or(FXAA_DEFAULT)
}

/// Write the smoothing filter, except VPX's default over an unset key: that
/// one stays unset, so that VPX keeps its own default, in VR too.
pub fn save_fxaa(config: &mut VpxConfig, fxaa: i32) {
    let unset = config.get_choice("Player", "FXAA", &FXAA_LABELS).is_none();
    if unset && fxaa == FXAA_DEFAULT {
        return;
    }
    config.set_i32("Player", "FXAA", fxaa);
}

/// Ambient occlusion, as the three states VPX's two keys (`DisableAO`,
/// `DynamicAO`) can describe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AmbientOcclusion {
    Off,
    Fixed,
    Moving,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Effects {
    pub ao: AmbientOcclusion,
    pub bloom: bool,
    pub motion_blur: bool,
    pub anisotropic: bool,
    pub screen_reflections: bool,
    /// Frames the GPU may queue: 1 to 3.
    pub prerendered_frames: i32,
    /// Level of detail of balls and ramps: 1 to 10.
    pub detail: i32,
}

impl Default for Effects {
    fn default() -> Self {
        Self {
            ao: AmbientOcclusion::Moving,
            bloom: true,
            motion_blur: true,
            anisotropic: true,
            // On since VPX 10.9 (off before)
            screen_reflections: true,
            prerendered_frames: 1,
            detail: 10,
        }
    }
}

impl Effects {
    pub fn load(config: &VpxConfig) -> Self {
        let d = Self::default();
        // Read the way VPX reads an on/off value: a number or a word
        let flag = |key: &str, default: bool| config.get_bool("Player", key).unwrap_or(default);
        let ao = if flag("DisableAO", false) {
            AmbientOcclusion::Off
        } else if flag("DynamicAO", true) {
            AmbientOcclusion::Moving
        } else {
            AmbientOcclusion::Fixed
        };
        Self {
            ao,
            bloom: !flag("ForceBloomOff", !d.bloom),
            motion_blur: !flag("ForceMotionBlurOff", !d.motion_blur),
            anisotropic: flag("ForceAnisotropicFiltering", d.anisotropic),
            screen_reflections: flag("SSRefl", d.screen_reflections),
            prerendered_frames: config
                .get_i32("Player", "MaxPrerenderedFrames")
                .unwrap_or(d.prerendered_frames)
                .clamp(1, 3),
            detail: config
                .get_i32("Player", "AlphaRampAccuracy")
                .unwrap_or(d.detail)
                .clamp(1, 10),
        }
    }

    pub fn save(&self, config: &mut VpxConfig) {
        let b = |v: bool| i32::from(v);
        config.set_i32("Player", "DisableAO", b(self.ao == AmbientOcclusion::Off));
        config.set_i32("Player", "DynamicAO", b(self.ao != AmbientOcclusion::Fixed));
        config.set_i32("Player", "ForceBloomOff", b(!self.bloom));
        config.set_i32("Player", "ForceMotionBlurOff", b(!self.motion_blur));
        config.set_i32("Player", "ForceAnisotropicFiltering", b(self.anisotropic));
        // Left unset while it is VPX's default (see the top of this file)
        let keeps_default = config.get_bool("Player", "SSRefl").is_none()
            && self.screen_reflections == Self::default().screen_reflections;
        if !keeps_default {
            config.set_i32("Player", "SSRefl", b(self.screen_reflections));
        }
        config.set_i32(
            "Player",
            "MaxPrerenderedFrames",
            self.prerendered_frames.clamp(1, 3),
        );
        config.set_i32("Player", "AlphaRampAccuracy", self.detail.clamp(1, 10));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> VpxConfig {
        let dir = std::env::temp_dir().join(format!("pinready-effects-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("VPinballX.ini");
        std::fs::write(&path, "[Player]\n").unwrap();
        VpxConfig::load(Some(&path)).unwrap()
    }

    #[test]
    fn an_empty_ini_reads_as_vpx_defaults() {
        assert_eq!(Effects::load(&config()), Effects::default());
    }

    #[test]
    fn what_is_saved_is_read_back() {
        let mut c = config();
        let e = Effects {
            ao: AmbientOcclusion::Fixed,
            bloom: false,
            motion_blur: false,
            anisotropic: false,
            screen_reflections: false,
            prerendered_frames: 2,
            detail: 6,
        };
        e.save(&mut c);
        assert_eq!(Effects::load(&c), e);
    }

    #[test]
    fn the_defaults_are_those_of_vpx_10_9() {
        let d = Effects::default();
        assert!(d.screen_reflections, "on since 10.9");
        assert!(d.bloom && d.motion_blur && d.anisotropic);
        assert_eq!(d.ao, AmbientOcclusion::Moving);
        assert_eq!((d.prerendered_frames, d.detail), (1, 10));
        assert_eq!(load_fxaa(&config()), 7, "Quality FAAA since 10.9");
        assert_eq!(FXAA_LABELS[FXAA_DEFAULT as usize], "Quality FAAA");
    }

    #[test]
    fn scene_reflections_turned_off_stay_off() {
        // What an older PinReady wrote, and the words VPX also reads
        for off in ["0", "false", "Off", "disable"] {
            let mut c = config();
            c.set("Player", "SSRefl", off);
            let e = Effects::load(&c);
            assert!(!e.screen_reflections, "{off}");
            // Saving the page without touching the box keeps them off
            e.save(&mut c);
            assert!(!Effects::load(&c).screen_reflections, "{off}");
        }
        // Unticked here: an explicit 0
        let mut c = config();
        Effects {
            screen_reflections: false,
            ..Effects::default()
        }
        .save(&mut c);
        assert_eq!(c.get("Player", "SSRefl"), Some("0".to_string()));
    }

    #[test]
    fn the_two_defaults_that_differ_in_vr_are_left_unset() {
        // No key, then the empty key VPX writes for a default
        for empty_keys in [false, true] {
            let mut c = config();
            if empty_keys {
                c.set("Player", "SSRefl", "");
                c.set("Player", "FXAA", "");
            }
            Effects::default().save(&mut c);
            let fxaa = load_fxaa(&c);
            save_fxaa(&mut c, fxaa);
            assert_eq!(c.get_bool("Player", "SSRefl"), None, "{empty_keys}");
            assert_eq!(c.get_i32("Player", "FXAA"), None, "{empty_keys}");
            // The other effects are written as before
            assert_eq!(c.get_i32("Player", "ForceBloomOff"), Some(0));
        }

        // A value already in the ini is a choice: it is written, the default
        // included, and so is any change made here
        let mut c = config();
        c.set("Player", "SSRefl", "0");
        c.set("Player", "FXAA", "2");
        Effects::default().save(&mut c);
        save_fxaa(&mut c, FXAA_DEFAULT);
        assert_eq!(c.get("Player", "SSRefl"), Some("1".to_string()));
        assert_eq!(c.get_i32("Player", "FXAA"), Some(7));

        let mut c = config();
        save_fxaa(&mut c, 0);
        assert_eq!(c.get_i32("Player", "FXAA"), Some(0));
    }

    #[test]
    fn the_smoothing_filter_is_read_as_vpx_reads_it() {
        let read = |value: &str| {
            let mut c = config();
            c.set("Player", "FXAA", value);
            load_fxaa(&c)
        };
        // What an older PinReady wrote for its own default stays a choice
        assert_eq!(read("0"), 0);
        assert_eq!(read("2"), 2);
        assert_eq!(read("7"), 7);
        // A label written by hand
        assert_eq!(read("Disabled"), 0);
        assert_eq!(read("Quality SMAA"), 6);
        // Not a value of the list: VPX uses its default, and so do we
        assert_eq!(read("8"), FXAA_DEFAULT);
        assert_eq!(read("-1"), FXAA_DEFAULT);
        assert_eq!(read(""), FXAA_DEFAULT);

        // A label is replaced by its number once the page is saved
        let mut c = config();
        c.set("Player", "FXAA", "Disabled");
        let fxaa = load_fxaa(&c);
        save_fxaa(&mut c, fxaa);
        assert_eq!(c.get_i32("Player", "FXAA"), Some(0));
    }

    #[test]
    fn the_three_ambient_occlusion_states_survive_a_round_trip() {
        for ao in [
            AmbientOcclusion::Off,
            AmbientOcclusion::Fixed,
            AmbientOcclusion::Moving,
        ] {
            let mut c = config();
            Effects {
                ao,
                ..Effects::default()
            }
            .save(&mut c);
            assert_eq!(Effects::load(&c).ao, ao);
        }
    }

    #[test]
    fn out_of_range_numbers_are_brought_back_in() {
        let mut c = config();
        c.set_i32("Player", "MaxPrerenderedFrames", 9);
        c.set_i32("Player", "AlphaRampAccuracy", 0);
        let e = Effects::load(&c);
        assert_eq!((e.prerendered_frames, e.detail), (3, 1));
    }
}
