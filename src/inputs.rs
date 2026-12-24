use sdl3_sys::everything::*;
use std::ffi::CStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

/// An input action that can be mapped to a key *and* a joystick button.
///
/// VPX supports alternatives (`Mapping.X = joy;btn | Key;sc`): pressing either
/// input triggers the action. The two slots are therefore independent —
/// capturing a key replaces only `keyboard`, capturing a button replaces only
/// `joystick` — and both are written to the ini side by side.
#[derive(Clone)]
#[allow(dead_code)] // `essential` carries the historical split that the unified inputs list no longer reads
pub struct InputAction {
    pub setting_id: &'static str,
    pub label: &'static str,
    pub default_scancode: SDL_Scancode,
    pub essential: bool,
    /// Custom keyboard binding (`None` = fall back to `default_scancode`).
    pub keyboard: Option<CapturedInput>,
    /// Joystick binding, alongside the keyboard one (`None` = unassigned).
    pub joystick: Option<CapturedInput>,
    /// The action is deliberately left without any key or button, not even
    /// the VPX default (an auto-map pass skipped it). Written as [`UNMAPPED`].
    pub unmapped: bool,
}

/// A captured input event (keyboard or joystick).
#[derive(Clone)]
pub enum CapturedInput {
    Keyboard {
        scancode: SDL_Scancode,
        name: String,
    },
    JoystickButton {
        device_id: String,
        button: u8,
        name: String,
    },
    #[allow(dead_code)]
    JoystickAxis {
        device_id: String,
        axis: u8,
        name: String,
    },
}

impl CapturedInput {
    /// Format as VPX ini mapping string.
    pub fn to_mapping_string(&self) -> String {
        match self {
            Self::Keyboard { scancode, .. } => {
                format!("Key;{}", scancode.0)
            }
            Self::JoystickButton {
                device_id, button, ..
            } => {
                format!("{device_id};{button}")
            }
            Self::JoystickAxis {
                device_id, axis, ..
            } => {
                format!("{device_id};{axis}")
            }
        }
    }

    pub fn display_name(&self) -> &str {
        match self {
            Self::Keyboard { name, .. }
            | Self::JoystickButton { name, .. }
            | Self::JoystickAxis { name, .. } => name,
        }
    }
}

/// Default keys older PinReady versions wrote for actions whose VPX default
/// has since changed. PinReady appends the default key to every mapping, so
/// these sit in many inis; they are read as "no custom key".
/// - Service 5 and 7: dropped in VPX rev 6500+ ("Don't overlay mapping for
///   extended service & volume buttons").
/// - Extra Ball / Buy-In: moved from B to 2 in VPX 10.9.0 RC3, where B is
///   VPinMAME's debug "add / remove ball" key again and cannot be remapped.
pub fn legacy_default_scancode(setting_id: &str) -> Option<SDL_Scancode> {
    match setting_id {
        "Service5" => Some(SDL_SCANCODE_6),
        "Service7" => Some(SDL_SCANCODE_MINUS),
        "ExtraBall" => Some(SDL_SCANCODE_B),
        _ => None,
    }
}

/// What goes in the ini for an action left without any binding. VPX reads an
/// empty value as "not set" and falls back to the action's default, so
/// "nothing" has to be spelled as a mapping that parses and never fires:
/// scancode 0 is no key.
pub const UNMAPPED: &str = "Key;0";

/// The value to write for `action`.
/// The keyboard slot always has a value (the custom key, else the VPX
/// default) so a cabinet with a keyboard can still use Esc / 5 / 1 for
/// debugging; an action left unmapped on purpose has none, not even that.
pub fn mapping_for_save(action: &InputAction) -> Option<String> {
    if action.unmapped && action.keyboard.is_none() && action.joystick.is_none() {
        return Some(UNMAPPED.to_string());
    }
    let keyboard = match &action.keyboard {
        Some(captured) => Some(captured.to_mapping_string()),
        None if action.default_scancode != SDL_SCANCODE_UNKNOWN => {
            Some(format!("Key;{}", action.default_scancode.0))
        }
        None => None,
    };
    let joystick = action.joystick.as_ref().map(|c| c.to_mapping_string());
    match (joystick, keyboard) {
        (Some(joy), Some(key)) => Some(format!("{joy} | {key}")),
        (Some(joy), None) => Some(joy),
        (None, Some(key)) => Some(key),
        // Nothing to bind and no default key either: an empty value is VPX's
        // "not set", which also clears whatever an older version left there.
        (None, None) => Some(String::new()),
    }
}

/// Joystick events sent from the SDL3 joystick thread to the UI.
#[derive(Clone)]
pub enum JoystickEvent {
    ButtonDown {
        device_id: String,
        button: u8,
        name: String,
    },
    ButtonUp {
        #[allow(dead_code)] // carried for symmetry with ButtonDown, reserved for future use
        device_id: String,
        button: u8,
    },
    #[allow(dead_code)]
    AxisMotion {
        device_id: String,
        axis: u8,
        name: String,
    },
    /// Live accelerometer/axis data for visualization (axis_id, normalized value -1.0 to 1.0)
    AccelUpdate { x: f32, y: f32 },
    /// A Pinscape controller was detected with this VPX device ID
    PinscapeDetected { vpx_id: String },
    /// A DudesCab controller was detected with this VPX device ID
    DudesCabDetected { vpx_id: String },
    /// A CSD PinOne controller was detected with this VPX device ID
    PinOneDetected { vpx_id: String },
    /// A generic gamepad was detected with this VPX device ID
    GamepadDetected { vpx_id: String, name: String },
}

/// Build the VPX-compatible device ID for an SDL joystick.
/// Format: `SDLJoy_<GUID>_<idIndex>` — `idIndex` is the 1-based count of
/// joysticks sharing this GUID earlier in `SDL_GetJoysticks` enumeration.
/// Mirrors VPX's `GetJoySettingId` (vpinball commit 64094acd7); serial is
/// no longer used because some manufacturers ship duplicate/empty serials.
unsafe fn vpx_device_id(joy: *mut sdl3_sys::everything::SDL_Joystick) -> String {
    unsafe {
        let guid = SDL_GetJoystickGUID(joy);
        let mut buf = [0u8; 64];
        SDL_GUIDToString(guid, buf.as_mut_ptr() as *mut _, buf.len() as i32);
        let guid_str = CStr::from_ptr(buf.as_ptr() as *const _).to_string_lossy();

        let mut id_index: u32 = 1;
        let mut count: i32 = 0;
        let ids = SDL_GetJoysticks(&mut count);
        if !ids.is_null() && count > 0 {
            for i in 0..count as usize {
                let jid = *ids.add(i);
                if SDL_GetJoystickFromID(jid) == joy {
                    break;
                }
                let other = SDL_GetJoystickGUIDForID(jid);
                if other == guid {
                    id_index += 1;
                }
            }
            SDL_free(ids as *mut _);
        }

        format!("SDLJoy_{guid_str}_{id_index}")
    }
}

/// Get a human-readable label for an SDL scancode, localised both to
/// the user's current keyboard layout (character keys) and to their UI
/// language (named keys like Escape / Home / Shift).
///
/// Pipeline:
///   1. `SDL_GetKeyName(SDL_GetKeyFromScancode(...))` — the standard SDL
///      layout-aware name. A FR AZERTY user sees `!` / `:` / `<`
///      directly for the character keys, instead of the US QWERTY
///      labels `/` / `.` / `NonUSBackslash`. VPX uses the same call.
///   2. `sdl_keybridge` — for *named* keys (Escape, Left Shift, ...),
///      replace SDL's English label with the localized glyph for the
///      current `rust_i18n::locale()`. Character keys (`a`, `!`, `<`)
///      pass through unchanged because `keycode_from_name` only resolves
///      named keys.
///
/// Falls back to the raw scancode name, then to a numeric form, so we
/// always return something the UI can show.
pub fn scancode_name(scancode: SDL_Scancode) -> String {
    let raw = unsafe {
        let keycode = SDL_GetKeyFromScancode(scancode, SDL_KMOD_NONE, false);
        let mut out = String::new();
        if keycode.0 != 0 {
            let name_ptr = SDL_GetKeyName(keycode);
            if !name_ptr.is_null() {
                let s = CStr::from_ptr(name_ptr).to_string_lossy().into_owned();
                if !s.is_empty() {
                    out = s;
                }
            }
        }
        if out.is_empty() {
            // Fallback: physical-position label (`Comma`,
            // `NonUSBackslash`…) when no layout character is available.
            let name_ptr = SDL_GetScancodeName(scancode);
            if !name_ptr.is_null() {
                let s = CStr::from_ptr(name_ptr).to_string_lossy().into_owned();
                if !s.is_empty() {
                    out = s;
                }
            }
        }
        out
    };

    if raw.is_empty() {
        return format!("Key {}", scancode.0);
    }
    localize_key_name(&raw)
}

/// Replace SDL's English label for a *named* key (Escape, Left Shift, F5...)
/// with the localized glyph for the current UI language via `sdl-keybridge`.
///
/// Character keys (`a`, `!`, `<`) are not named keys — `keycode_from_name`
/// returns `None` for them and we pass through SDL's layout-aware label.
fn localize_key_name(raw: &str) -> String {
    let Some(keycode) = sdl_keybridge::keycode_from_name(raw) else {
        return raw.to_string();
    };
    // Reverse-lookup a scancode for that keycode — we just need *any*
    // scancode that maps to it on US QWERTY so `resolve` can return the
    // localized glyph for the named key. Layout choice doesn't matter
    // for named keys (Escape is Escape on every layout).
    let Some(scancode) = sdl_keybridge::scancode_for(keycode, "windows/en-t-k0-windows") else {
        return raw.to_string();
    };
    let locale = rust_i18n::locale();
    let resolved = sdl_keybridge::resolve(
        scancode,
        sdl_keybridge::KeyMod(0),
        "windows/en-t-k0-windows",
        &locale,
        sdl_keybridge::LabelStyle::Textual,
        &sdl_keybridge::MultiLocalizer::new(),
    );
    if resolved.glyph_local.is_empty() {
        raw.to_string()
    } else {
        resolved.glyph_local.into_owned()
    }
}

/// Convert an egui::Key to an SDL_Scancode.
/// This allows capturing keyboard input via egui (which has the window focus)
/// instead of a separate SDL3 thread.
pub fn egui_key_to_scancode(key: egui::Key) -> Option<SDL_Scancode> {
    use egui::Key;
    let sc = match key {
        Key::A => SDL_SCANCODE_A,
        Key::B => SDL_SCANCODE_B,
        Key::C => SDL_SCANCODE_C,
        Key::D => SDL_SCANCODE_D,
        Key::E => SDL_SCANCODE_E,
        Key::F => SDL_SCANCODE_F,
        Key::G => SDL_SCANCODE_G,
        Key::H => SDL_SCANCODE_H,
        Key::I => SDL_SCANCODE_I,
        Key::J => SDL_SCANCODE_J,
        Key::K => SDL_SCANCODE_K,
        Key::L => SDL_SCANCODE_L,
        Key::M => SDL_SCANCODE_M,
        Key::N => SDL_SCANCODE_N,
        Key::O => SDL_SCANCODE_O,
        Key::P => SDL_SCANCODE_P,
        Key::Q => SDL_SCANCODE_Q,
        Key::R => SDL_SCANCODE_R,
        Key::S => SDL_SCANCODE_S,
        Key::T => SDL_SCANCODE_T,
        Key::U => SDL_SCANCODE_U,
        Key::V => SDL_SCANCODE_V,
        Key::W => SDL_SCANCODE_W,
        Key::X => SDL_SCANCODE_X,
        Key::Y => SDL_SCANCODE_Y,
        Key::Z => SDL_SCANCODE_Z,
        Key::Num0 => SDL_SCANCODE_0,
        Key::Num1 => SDL_SCANCODE_1,
        Key::Num2 => SDL_SCANCODE_2,
        Key::Num3 => SDL_SCANCODE_3,
        Key::Num4 => SDL_SCANCODE_4,
        Key::Num5 => SDL_SCANCODE_5,
        Key::Num6 => SDL_SCANCODE_6,
        Key::Num7 => SDL_SCANCODE_7,
        Key::Num8 => SDL_SCANCODE_8,
        Key::Num9 => SDL_SCANCODE_9,
        Key::Escape => SDL_SCANCODE_ESCAPE,
        Key::Tab => SDL_SCANCODE_TAB,
        Key::Space => SDL_SCANCODE_SPACE,
        Key::Enter => SDL_SCANCODE_RETURN,
        Key::Backspace => SDL_SCANCODE_BACKSPACE,
        Key::Delete => SDL_SCANCODE_DELETE,
        Key::Home => SDL_SCANCODE_HOME,
        Key::End => SDL_SCANCODE_END,
        Key::PageUp => SDL_SCANCODE_PAGEUP,
        Key::PageDown => SDL_SCANCODE_PAGEDOWN,
        Key::ArrowUp => SDL_SCANCODE_UP,
        Key::ArrowDown => SDL_SCANCODE_DOWN,
        Key::ArrowLeft => SDL_SCANCODE_LEFT,
        Key::ArrowRight => SDL_SCANCODE_RIGHT,
        Key::F1 => SDL_SCANCODE_F1,
        Key::F2 => SDL_SCANCODE_F2,
        Key::F3 => SDL_SCANCODE_F3,
        Key::F4 => SDL_SCANCODE_F4,
        Key::F5 => SDL_SCANCODE_F5,
        Key::F6 => SDL_SCANCODE_F6,
        Key::F7 => SDL_SCANCODE_F7,
        Key::F8 => SDL_SCANCODE_F8,
        Key::F9 => SDL_SCANCODE_F9,
        Key::F10 => SDL_SCANCODE_F10,
        Key::F11 => SDL_SCANCODE_F11,
        Key::F12 => SDL_SCANCODE_F12,
        // Punctuation — physical positions on a US QWERTY keyboard.
        // These are what egui delivers via `physical_key` regardless of
        // keyboard layout.
        Key::Minus => SDL_SCANCODE_MINUS,
        Key::Equals => SDL_SCANCODE_EQUALS,
        Key::Comma => SDL_SCANCODE_COMMA,
        Key::Period => SDL_SCANCODE_PERIOD,
        Key::Slash => SDL_SCANCODE_SLASH,
        Key::Semicolon => SDL_SCANCODE_SEMICOLON,
        Key::Quote => SDL_SCANCODE_APOSTROPHE,
        Key::Backslash => SDL_SCANCODE_BACKSLASH,
        Key::Backtick => SDL_SCANCODE_GRAVE,
        Key::OpenBracket => SDL_SCANCODE_LEFTBRACKET,
        Key::CloseBracket => SDL_SCANCODE_RIGHTBRACKET,
        // Shifted-logical fallbacks — if for some reason only the logical
        // `key` is available (no physical), map to the un-shifted physical
        // scancode of the key that produces that character on US QWERTY.
        // Example: user pressed Shift+1 → logical key is Exclamationmark,
        // the underlying physical key is Num1 → SDL_SCANCODE_1.
        Key::Exclamationmark => SDL_SCANCODE_1,
        Key::Questionmark => SDL_SCANCODE_SLASH,
        Key::Pipe => SDL_SCANCODE_BACKSLASH,
        Key::Colon => SDL_SCANCODE_SEMICOLON,
        Key::Plus => SDL_SCANCODE_EQUALS,
        Key::OpenCurlyBracket => SDL_SCANCODE_LEFTBRACKET,
        Key::CloseCurlyBracket => SDL_SCANCODE_RIGHTBRACKET,

        // Physical L/R modifier keys — our egui fork surfaces these
        // distinctly so we no longer need device_query to resolve the
        // side from global OS state.
        Key::ShiftLeft => SDL_SCANCODE_LSHIFT,
        Key::ShiftRight => SDL_SCANCODE_RSHIFT,
        Key::ControlLeft => SDL_SCANCODE_LCTRL,
        Key::ControlRight => SDL_SCANCODE_RCTRL,
        Key::AltLeft => SDL_SCANCODE_LALT,
        Key::AltRight => SDL_SCANCODE_RALT,
        Key::SuperLeft => SDL_SCANCODE_LGUI,
        Key::SuperRight => SDL_SCANCODE_RGUI,

        // ISO 102nd key — FR AZERTY `<>|`, UK `\|`.
        Key::IntlBackslash => SDL_SCANCODE_NONUSBACKSLASH,

        _ => return None,
    };
    Some(sc)
}

/// Check for modifier keys pressed in egui and return the matching SDL
/// scancode. Kept as a fallback for the case where the capture code
/// sees `modifiers.shift/ctrl/alt` set but no `Event::Key` with the
/// corresponding `Key::ShiftLeft/Right/...` reached us (e.g. a very old
/// winit build, or a platform where physical keys aren't surfaced).
/// With the current egui fork, `Event::Key` should always carry the
/// distinct side, so this path is rarely hit — when it is, we default
/// to the left variant.
pub fn egui_modifiers_to_scancode(modifiers: &egui::Modifiers) -> Option<SDL_Scancode> {
    if modifiers.shift && !modifiers.ctrl && !modifiers.alt {
        Some(SDL_SCANCODE_LSHIFT)
    } else if modifiers.ctrl && !modifiers.shift && !modifiers.alt {
        Some(SDL_SCANCODE_LCTRL)
    } else if modifiers.alt && !modifiers.shift && !modifiers.ctrl {
        Some(SDL_SCANCODE_LALT)
    } else {
        None
    }
}

/// Build the list of all mappable actions with their defaults.
pub fn default_actions() -> Vec<InputAction> {
    vec![
        // Essential — flippers, staged, magna, game commands
        InputAction {
            setting_id: "LeftFlipper",
            label: "input_left_flipper",
            default_scancode: SDL_SCANCODE_LSHIFT,
            essential: true,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "RightFlipper",
            label: "input_right_flipper",
            default_scancode: SDL_SCANCODE_RSHIFT,
            essential: true,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "LeftStagedFlipper",
            label: "input_left_staged_flipper",
            default_scancode: SDL_SCANCODE_LSHIFT,
            essential: true,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "RightStagedFlipper",
            label: "input_right_staged_flipper",
            default_scancode: SDL_SCANCODE_RSHIFT,
            essential: true,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "LeftMagna",
            label: "input_left_magna",
            default_scancode: SDL_SCANCODE_LCTRL,
            essential: true,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "RightMagna",
            label: "input_right_magna",
            default_scancode: SDL_SCANCODE_RCTRL,
            essential: true,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "Lockbar",
            label: "input_lockbar",
            default_scancode: SDL_SCANCODE_LALT,
            essential: true,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "ExtraBall",
            label: "input_extra_ball",
            default_scancode: SDL_SCANCODE_2,
            essential: true,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "LaunchBall",
            label: "input_launch_ball",
            default_scancode: SDL_SCANCODE_RETURN,
            essential: true,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "Start",
            label: "input_start",
            default_scancode: SDL_SCANCODE_1,
            essential: true,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "Credit1",
            label: "input_add_credit",
            default_scancode: SDL_SCANCODE_5,
            essential: true,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "ExitGame",
            label: "input_exit_game",
            default_scancode: SDL_SCANCODE_ESCAPE,
            essential: true,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        // Advanced — coin door, services, keyboard nudge, etc.
        InputAction {
            setting_id: "Credit2",
            label: "input_credit_2",
            default_scancode: SDL_SCANCODE_4,
            essential: false,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "Credit3",
            label: "input_credit_3",
            default_scancode: SDL_SCANCODE_3,
            essential: false,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "Credit4",
            label: "input_credit_4",
            default_scancode: SDL_SCANCODE_6,
            essential: false,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "CoinDoor",
            label: "input_coin_door",
            default_scancode: SDL_SCANCODE_END,
            essential: false,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "SlamTilt",
            label: "input_slam_tilt",
            default_scancode: SDL_SCANCODE_HOME,
            essential: false,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "Reset",
            label: "input_reset",
            default_scancode: SDL_SCANCODE_F3,
            essential: false,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "Service1",
            label: "input_service1",
            default_scancode: SDL_SCANCODE_7,
            essential: false,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "Service2",
            label: "input_service2",
            default_scancode: SDL_SCANCODE_8,
            essential: false,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "Service3",
            label: "input_service3",
            default_scancode: SDL_SCANCODE_9,
            essential: false,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "Service4",
            label: "input_service4",
            default_scancode: SDL_SCANCODE_0,
            essential: false,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "Service5",
            label: "input_service5",
            default_scancode: SDL_SCANCODE_UNKNOWN,
            essential: false,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "Service6",
            label: "input_service6",
            default_scancode: SDL_SCANCODE_PAGEUP,
            essential: false,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "Service7",
            label: "input_service7",
            default_scancode: SDL_SCANCODE_UNKNOWN,
            essential: false,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "Service8",
            label: "input_service8",
            default_scancode: SDL_SCANCODE_UNKNOWN,
            essential: false,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "LeftNudge",
            label: "input_left_nudge",
            default_scancode: SDL_SCANCODE_Z,
            essential: false,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "RightNudge",
            label: "input_right_nudge",
            default_scancode: SDL_SCANCODE_SLASH,
            essential: false,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "CenterNudge",
            label: "input_center_nudge",
            default_scancode: SDL_SCANCODE_SPACE,
            essential: false,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "Tilt",
            label: "input_tilt",
            default_scancode: SDL_SCANCODE_T,
            essential: false,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "Pause",
            label: "input_pause",
            default_scancode: SDL_SCANCODE_P,
            essential: false,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "VolumeDown",
            label: "input_volume_down",
            default_scancode: SDL_SCANCODE_MINUS,
            essential: false,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "VolumeUp",
            label: "input_volume_up",
            default_scancode: SDL_SCANCODE_EQUALS,
            essential: false,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "Custom1",
            label: "input_custom1",
            default_scancode: SDL_SCANCODE_UNKNOWN,
            essential: false,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "Custom2",
            label: "input_custom2",
            default_scancode: SDL_SCANCODE_UNKNOWN,
            essential: false,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "Custom3",
            label: "input_custom3",
            default_scancode: SDL_SCANCODE_UNKNOWN,
            essential: false,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
        InputAction {
            setting_id: "Custom4",
            label: "input_custom4",
            default_scancode: SDL_SCANCODE_UNKNOWN,
            essential: false,
            keyboard: None,
            joystick: None,
            unmapped: false,
        },
    ]
}

/// Pinball controller profile names for UI display. The combo box appends a
/// localized "None" entry at index [`PINSCAPE_PROFILE_NONE`] — selecting it
/// clears the joystick defaults and stops detection from re-applying them.
pub const PINSCAPE_PROFILES: &[&str] = &[
    "KL25Z (KL Shield / Brain / Rig Master)",
    "Pico (OpenPinballDevice)",
    "DudesCab (Arnoz)",
    "CSD PinOne",
];

/// Sentinel profile index meaning "no controller profile / no defaults".
pub const PINSCAPE_PROFILE_NONE: usize = PINSCAPE_PROFILES.len();

/// Default button mappings for each Pinscape profile.
/// Returns (action_setting_id, button_number) pairs.
///
/// KL25Z mapping verified with jstest on KL Shield V5.1 (Arnoz default config):
/// 0=START, 1=EXTRA-B, 2=COIN1, 3=COIN2, 4=L BALL, 5=EXIT, 6=QUIT,
/// 7=L FLIPP, 8=R FLIPP, 9=L MAGNA, 10=R MAGNA, 11=FIRE, 12=TILT,
/// 13=DOOR, 14=SERVICE EXIT, 15=SERVICE -, 16=SERVICE +, 17=ENTER,
/// 18=N.M., 19=VOL-, 20=VOL+
pub fn pinscape_button_defaults(profile: usize) -> &'static [(&'static str, u8)] {
    match profile {
        // KL25Z with KL Shield V5.1 / Brain / Rig Master (Arnoz default config)
        // Verified via jstest on physical hardware
        0 => &[
            ("Start", 0),
            ("ExtraBall", 1),
            ("Credit1", 2),
            ("Credit2", 3),
            ("LaunchBall", 4),
            ("ExitGame", 5),
            // 6 = QUIT (VP editor only, not mapped in game)
            ("LeftFlipper", 7),
            ("RightFlipper", 8),
            ("LeftMagna", 9),
            ("RightMagna", 10),
            ("LeftStagedFlipper", 7), // same physical button as flipper (double switch stack)
            ("RightStagedFlipper", 8), // same physical button as flipper (double switch stack)
            ("Lockbar", 11),
            ("CoinDoor", 13),
            ("Service1", 14),
            ("Service2", 15),
            ("Service3", 16),
            ("Service4", 17),
            // 18 = Night Mode (not a VPX action)
            ("VolumeDown", 19),
            ("VolumeUp", 20),
        ],
        // Pinscape Pico — OpenPinballDevice standard
        1 => &[
            ("Start", 0),
            ("ExitGame", 1),
            ("ExtraBall", 2),
            ("Credit1", 3),
            ("Credit2", 4),
            ("Credit3", 5),
            ("Credit4", 6),
            ("LaunchBall", 7),
            ("Lockbar", 8),
            ("LeftFlipper", 9),
            ("RightFlipper", 10),
            ("LeftStagedFlipper", 11),
            ("RightStagedFlipper", 12),
            ("LeftMagna", 13),
            ("RightMagna", 14),
            ("SlamTilt", 16),
            ("CoinDoor", 17),
            ("Service1", 18),
            ("Service2", 19),
            ("Service3", 20),
            ("Service4", 21),
            ("LeftNudge", 22),
            ("CenterNudge", 23),
            ("RightNudge", 24),
            ("VolumeUp", 25),
            ("VolumeDown", 26),
        ],
        // DudesCab (Arnoz) — from official mapping table
        // Note: DudesCab numbers buttons from 1, SDL3 from 0, so btn_gamepad - 1 = SDL button
        2 => &[
            ("Start", 0),      // Gamepad 1
            ("ExtraBall", 1),  // Gamepad 2
            ("Credit1", 2),    // Gamepad 3
            ("Credit2", 3),    // Gamepad 4
            ("LaunchBall", 4), // Gamepad 5
            ("ExitGame", 5),   // Gamepad 6 (Return = exit to menu)
            // 6 = Exit/Quit to editor (X key) — not mapped in game
            ("LeftFlipper", 7),        // Gamepad 8
            ("RightFlipper", 8),       // Gamepad 9
            ("LeftMagna", 9),          // Gamepad 10
            ("RightMagna", 10),        // Gamepad 11
            ("LeftStagedFlipper", 7),  // same physical button as flipper
            ("RightStagedFlipper", 8), // same physical button as flipper
            ("Lockbar", 12),           // Gamepad 13 (Fire)
            ("CoinDoor", 13),          // Gamepad 14
            ("Service1", 14),          // Gamepad 15 (ROM Exit)
            ("Service2", 15),          // Gamepad 16 (ROM -)
            ("Service3", 16),          // Gamepad 17 (ROM +)
            ("Service4", 17),          // Gamepad 18 (ROM Enter)
            ("VolumeDown", 18),        // Gamepad 19
            ("VolumeUp", 19),          // Gamepad 20
                                       // 20-23 = DPAD (handled as hat, not buttons)
                                       // 24 = NightMode (DO NOT REMAP)
                                       // 25-30 = Spare 1-6
                                       // 31 = Calib (DO NOT REMAP)
        ],
        // CSD PinOne — from VPX calibration screenshot (VPX buttons are 1-indexed, SDL 0-indexed)
        // Device identifies as "Clev Soft PinOne" (VID 0x0E8F, PID 0x9207 — SDL's
        // joystick GUID shows it as "0792" because it stores the PID little-endian)
        // Axes: X=nudge L/R (Accel), Y=nudge U/D (Accel), Z=plunger (Position)
        3 => &[
            ("RightFlipper", 0), // VPX Button 1
            ("RightMagna", 1),   // VPX Button 2
            ("LeftFlipper", 2),  // VPX Button 3
            ("LeftMagna", 3),    // VPX Button 4
            ("ExtraBall", 4),    // VPX Button 5 (EB BuyIn)
            ("Start", 5),        // VPX Button 6
            ("Credit1", 6),      // VPX Button 7
            ("ExitGame", 7),     // VPX Button 8
            ("Lockbar", 8),      // VPX Button 9 (Menu / Fire)
            ("VolumeUp", 15),    // VPX Button 16
            ("VolumeDown", 16),  // VPX Button 17
            ("CoinDoor", 17),    // VPX Button 18
            ("Service1", 18),    // VPX Button 19 (Cancel)
            ("Service2", 19),    // VPX Button 20 (Down)
            ("Service3", 20),    // VPX Button 21 (Up)
            ("Service4", 21),    // VPX Button 22 (Enter)
            ("LaunchBall", 23),  // VPX Button 24 (Plunger digital)
        ],
        // PINSCAPE_PROFILE_NONE (or anything unknown): no defaults.
        _ => &[],
    }
}

/// Check if any two actions share the same key binding.
/// Pairs of action ids that are *expected* to share the same physical
/// key — pincab staged flippers are literally a second switch on the
/// same flipper button stack, so the default mapping collides with the
/// flipper by design. Skip these in conflict reporting so the wizard
/// doesn't flag them as errors.
const INTENTIONAL_COLLISIONS: &[(&str, &str)] = &[
    ("LeftFlipper", "LeftStagedFlipper"),
    ("RightFlipper", "RightStagedFlipper"),
];

fn is_intentional_collision(a: &str, b: &str) -> bool {
    INTENTIONAL_COLLISIONS
        .iter()
        .any(|&(x, y)| (a == x && b == y) || (a == y && b == x))
}

pub fn find_conflicts(actions: &[InputAction]) -> Vec<(usize, usize)> {
    let mut conflicts = Vec::new();
    for i in 0..actions.len() {
        for j in (i + 1)..actions.len() {
            if is_intentional_collision(actions[i].setting_id, actions[j].setting_id) {
                continue;
            }
            let a = effective_scancode(&actions[i]);
            let b = effective_scancode(&actions[j]);
            let keyboard_clash = a != SDL_SCANCODE_UNKNOWN && a == b;
            // Same physical button on two actions clashes too — keyboard and
            // joystick slots are independent, so check them independently.
            let joystick_clash = match (&actions[i].joystick, &actions[j].joystick) {
                (
                    Some(CapturedInput::JoystickButton {
                        device_id: da,
                        button: ba,
                        ..
                    }),
                    Some(CapturedInput::JoystickButton {
                        device_id: db,
                        button: bb,
                        ..
                    }),
                ) => da == db && ba == bb,
                _ => false,
            };
            if keyboard_clash || joystick_clash {
                conflicts.push((i, j));
            }
        }
    }
    conflicts
}

pub(crate) fn effective_scancode(action: &InputAction) -> SDL_Scancode {
    match &action.keyboard {
        Some(CapturedInput::Keyboard { scancode, .. }) => *scancode,
        None => action.default_scancode,
        _ => SDL_SCANCODE_UNKNOWN,
    }
}

/// Info about an opened joystick for direct polling.
struct OpenedJoystick {
    id: SDL_JoystickID,
    handle: *mut sdl3_sys::everything::SDL_Joystick,
    vpx_id: String,
    num_buttons: i32,
    num_axes: i32,
    prev_buttons: Vec<bool>,
    /// Pre-built button names to avoid format!() in the 100Hz polling loop
    button_names: Vec<String>,
    /// Pre-built axis names
    axis_names: Vec<String>,
}

/// Rest-centred normalization of a raw SDL axis to -1.0..1.0.
///
/// A pad or accelerometer whose axis runs over an even number of steps has
/// no exact centre: an 0..255 axis rests at 128 while the true middle is
/// 127.5, and SDL maps that half-step to +128 instead of 0. The tilt
/// visualization amplifies the value up to 8x, so that quantisation
/// artefact alone parks the dot a couple of pixels off the crosshair with
/// nothing plugged in but a controller at rest. Half a percent of full
/// scale is below any usable nudge, so treat it as centred.
fn normalize_axis(raw: i16) -> f32 {
    const REST_EPSILON: i16 = 196; // 0.6% of full scale, > the 128 half-step
    if raw.abs() <= REST_EPSILON {
        0.0
    } else {
        raw as f32 / 32767.0
    }
}

/// How often the polling thread looks for joysticks it has not opened yet.
/// SDL keeps its device list current by itself (`SDL_UpdateJoysticks` runs
/// the hotplug detection), so this only decides how soon a pad that appears
/// later — plugged in, or released late by another process — starts working.
const JOYSTICK_RESCAN_INTERVAL: std::time::Duration = std::time::Duration::from_secs(2);

/// Open one SDL joystick and announce the controllers PinReady recognises.
/// Returns `None` — and says why in the log — when the device cannot be used.
unsafe fn open_joystick(
    jid: SDL_JoystickID,
    evt_tx: &crossbeam_channel::Sender<JoystickEvent>,
) -> Option<OpenedJoystick> {
    unsafe {
        let joy = SDL_OpenJoystick(jid);
        if joy.is_null() {
            // Never silent: a pad SDL lists but cannot open looks, from the
            // launcher, exactly like a dead pad.
            log::warn!(
                "Could not open joystick {} ({}): {}",
                jid.0,
                name_or_placeholder(SDL_GetJoystickNameForID(jid), jid),
                CStr::from_ptr(SDL_GetError()).to_string_lossy()
            );
            return None;
        }
        let name = name_or_placeholder(SDL_GetJoystickName(joy), jid);
        let dev_id = vpx_device_id(joy);
        let num_buttons = SDL_GetNumJoystickButtons(joy);
        let num_axes = SDL_GetNumJoystickAxes(joy);
        log::info!(
            "Opened joystick: {} (vpx_id={}, buttons={}, axes={})",
            name,
            dev_id,
            num_buttons,
            num_axes
        );
        // SDL3 returns -1 on failure. Casting a negative i32 to
        // usize yields a value near 2^64 which then blows up
        // `vec![false; n]` a few lines down — reserve gigabytes
        // of address space, kill the process. Skip the device.
        if num_buttons < 0 || num_axes < 0 {
            log::warn!(
                "Skipping joystick {}: SDL returned buttons={} axes={} (probable driver failure): {}",
                dev_id,
                num_buttons,
                num_axes,
                CStr::from_ptr(SDL_GetError()).to_string_lossy()
            );
            SDL_CloseJoystick(joy);
            return None;
        }
        // Detect pinball controllers (device ID is now GUID-based, so we
        // can no longer fingerprint by serial substring — match on name).
        if name.contains("Pinscape") {
            log::info!("Pinscape controller detected: {}", dev_id);
            let _ = evt_tx.send(JoystickEvent::PinscapeDetected {
                vpx_id: dev_id.clone(),
            });
        } else if name.contains("DudesCab") {
            log::info!("DudesCab controller detected: {}", dev_id);
            let _ = evt_tx.send(JoystickEvent::DudesCabDetected {
                vpx_id: dev_id.clone(),
            });
        } else if name.contains("PinOne") {
            log::info!("CSD PinOne controller detected: {}", dev_id);
            let _ = evt_tx.send(JoystickEvent::PinOneDetected {
                vpx_id: dev_id.clone(),
            });
        } else if SDL_IsGamepad(jid) {
            // Generic gamepad (Xbox, PS, etc.)
            log::info!("Gamepad detected: {} ({})", name, dev_id);
            let _ = evt_tx.send(JoystickEvent::GamepadDetected {
                vpx_id: dev_id.clone(),
                name: name.clone(),
            });
        }
        // Pre-build names to avoid format!() in the hot polling loop
        let button_names: Vec<String> = (0..num_buttons)
            .map(|b| format!("{} Button {}", dev_id, b))
            .collect();
        let axis_names: Vec<String> = (0..num_axes)
            .map(|a| format!("{} Axis {}", dev_id, a))
            .collect();
        Some(OpenedJoystick {
            id: jid,
            handle: joy,
            vpx_id: dev_id,
            num_buttons,
            num_axes,
            prev_buttons: vec![false; num_buttons as usize],
            button_names,
            axis_names,
        })
    }
}

unsafe fn name_or_placeholder(ptr: *const core::ffi::c_char, jid: SDL_JoystickID) -> String {
    if ptr.is_null() {
        format!("Joystick {}", jid.0)
    } else {
        unsafe { CStr::from_ptr(ptr) }
            .to_string_lossy()
            .into_owned()
    }
}

/// The joysticks SDL currently lists, as instance ids.
unsafe fn listed_joysticks() -> Vec<SDL_JoystickID> {
    unsafe {
        let mut count: i32 = 0;
        let ids = SDL_GetJoysticks(&mut count);
        if ids.is_null() {
            return Vec::new();
        }
        // Guard: SDL_GetJoysticks writes 0 (or leaves the initial value) on
        // failure; a negative or absurdly large value must never reach the
        // `as usize` cast below — otherwise the Vec balloons and OOMs the
        // process. Seen in the wild on a broken VPX build that stubbed out
        // the joystick subsystem.
        let count = count.max(0) as usize;
        let listed = (0..count).map(|i| *ids.add(i)).collect();
        SDL_free(ids as *mut _);
        listed
    }
}

/// The listed joysticks that are neither open nor already given up on.
fn joysticks_to_open<Id: Copy + PartialEq>(listed: &[Id], opened: &[Id], failed: &[Id]) -> Vec<Id> {
    listed
        .iter()
        .copied()
        .filter(|id| !opened.contains(id) && !failed.contains(id))
        .collect()
}

/// Spawn the SDL3 joystick polling thread (keyboard is handled via egui).
/// Uses direct state polling (SDL_GetJoystickButton/Axis) instead of SDL_PollEvent
/// to avoid the SDL3 main-thread assertion on event pumping.
/// Returns the event receiver, the running flag (set to false to stop the
/// thread), and the JoinHandle. The thread does no SDL3 teardown of its
/// own — `App::shutdown_sdl_threads` runs `SDL_Quit()` once both worker
/// threads have joined.
///
/// Must be called from the thread that later calls `SDL_Quit()` (the UI
/// thread): on Windows the joystick subsystem is initialised right here, see
/// below.
pub fn spawn_joystick_thread() -> (
    crossbeam_channel::Receiver<JoystickEvent>,
    Arc<AtomicBool>,
    thread::JoinHandle<()>,
) {
    let (evt_tx, evt_rx) = crossbeam_channel::unbounded::<JoystickEvent>();
    let running = Arc::new(AtomicBool::new(true));
    let running_thread = running.clone();

    unsafe {
        // PinReady never opens an SDL window, so SDL has no focus to gate
        // joystick input on today. Say it explicitly anyway: the launcher must
        // keep reading the cabinet buttons while its window is not in front,
        // which is exactly the state it is in right after VPX exits.
        SDL_SetHint(SDL_HINT_JOYSTICK_ALLOW_BACKGROUND_EVENTS, c"1".as_ptr());
    }

    // Windows: SDL's DirectInput backend opens every pad against a hidden
    // helper window that `SDL_InitSubSystem(JOYSTICK)` creates on the calling
    // thread. Created on the polling thread, that window dies with it when
    // the thread is joined before a VPX launch; `SDL_Quit()` on the UI thread
    // then fails to destroy it (`DestroyWindow` is thread-bound), so SDL keeps
    // the stale handle and the next init reuses it. Every
    // `SetCooperativeLevel` on it fails, every pad fails to open, and the
    // launcher came back from VPX with "0 joystick(s) found" and dead cabinet
    // buttons. Initialising here puts the window on the UI thread, which is
    // the one calling `SDL_Quit()`: it is destroyed and recreated cleanly
    // around every VPX run. The polling thread's own init below then only
    // takes a reference.
    //
    // Windows only: on macOS the IOKit backend schedules its HID manager on
    // the run loop of the initialising thread and pumps the run loop of the
    // updating one, so init and polling must stay on the same thread there.
    #[cfg(target_os = "windows")]
    unsafe {
        if !SDL_InitSubSystem(SDL_INIT_JOYSTICK) {
            log::error!(
                "SDL_InitSubSystem(JOYSTICK) failed on the UI thread: {:?}",
                CStr::from_ptr(SDL_GetError())
            );
        }
    }

    let handle = thread::spawn(move || {
        unsafe {
            // Init joystick subsystem in this thread
            if !SDL_InitSubSystem(SDL_INIT_JOYSTICK) {
                log::error!(
                    "Joystick thread: SDL_InitSubSystem failed: {:?}",
                    CStr::from_ptr(SDL_GetError())
                );
                return;
            }

            let listed = listed_joysticks();
            let mut joysticks: Vec<OpenedJoystick> = Vec::with_capacity(listed.len());
            // Pads SDL lists but refused to open: tried once per session, so
            // a broken device does not flood the log every rescan.
            let mut failed: Vec<SDL_JoystickID> = Vec::new();
            for jid in &listed {
                match open_joystick(*jid, &evt_tx) {
                    Some(js) => joysticks.push(js),
                    None => failed.push(*jid),
                }
            }
            log::info!(
                "Joystick thread started, {} joystick(s) found ({} listed by SDL)",
                joysticks.len(),
                listed.len()
            );
            let mut next_rescan = std::time::Instant::now() + JOYSTICK_RESCAN_INTERVAL;

            while running_thread.load(Ordering::Relaxed) {
                // Update joystick state (required before reading)
                SDL_UpdateJoysticks();

                if std::time::Instant::now() >= next_rescan {
                    next_rescan = std::time::Instant::now() + JOYSTICK_RESCAN_INTERVAL;
                    joysticks.retain(|js| {
                        let connected = SDL_JoystickConnected(js.handle);
                        if !connected {
                            log::info!("Joystick disconnected: {}", js.vpx_id);
                            SDL_CloseJoystick(js.handle);
                        }
                        connected
                    });
                    let opened: Vec<SDL_JoystickID> = joysticks.iter().map(|js| js.id).collect();
                    for jid in joysticks_to_open(&listed_joysticks(), &opened, &failed) {
                        match open_joystick(jid, &evt_tx) {
                            Some(js) => joysticks.push(js),
                            None => failed.push(jid),
                        }
                    }
                }

                for js in &mut joysticks {
                    // Poll buttons — detect newly pressed (only allocate on actual press)
                    for b in 0..js.num_buttons {
                        let pressed = SDL_GetJoystickButton(js.handle, b);
                        let idx = b as usize;
                        let was_pressed = js.prev_buttons[idx];
                        if pressed && !was_pressed {
                            let _ = evt_tx.send(JoystickEvent::ButtonDown {
                                device_id: js.vpx_id.clone(),
                                button: b as u8,
                                name: js.button_names[idx].clone(),
                            });
                        } else if !pressed && was_pressed {
                            let _ = evt_tx.send(JoystickEvent::ButtonUp {
                                device_id: js.vpx_id.clone(),
                                button: b as u8,
                            });
                        }
                        js.prev_buttons[idx] = pressed;
                    }

                    // Poll axes — capture big movements for input binding
                    for a in 0..js.num_axes {
                        let value = SDL_GetJoystickAxis(js.handle, a);
                        if value.abs() > 16000 {
                            let _ = evt_tx.send(JoystickEvent::AxisMotion {
                                device_id: js.vpx_id.clone(),
                                axis: a as u8,
                                name: js.axis_names[a as usize].clone(),
                            });
                        }
                    }

                    // Send raw normalized accel data for tilt visualization (axes 0+1)
                    if js.num_axes >= 2 {
                        let ax = normalize_axis(SDL_GetJoystickAxis(js.handle, 0));
                        let ay = normalize_axis(SDL_GetJoystickAxis(js.handle, 1));
                        let _ = evt_tx.send(JoystickEvent::AccelUpdate { x: ax, y: ay });
                    }
                }

                std::thread::sleep(std::time::Duration::from_millis(10));
            }

            // Just exit. No SDL_CloseJoystick / SDL_QuitSubSystem here:
            // `App::shutdown_sdl_threads` calls `SDL_Quit()` on the main
            // thread once both worker threads have joined, which nukes
            // every subsystem + handle in one shot. No need for refcount
            // bookkeeping per thread.
            //
            // Except on macOS, where the HID manager is scheduled on the run
            // loop of this thread, which goes with it: `SDL_Quit()` on the
            // main thread then took it off a run loop that was freed, and
            // PinReady crashed at each table launch.
            #[cfg(target_os = "macos")]
            SDL_QuitSubSystem(SDL_INIT_JOYSTICK);
            let _ = joysticks; // kept alive for the loop, dropped on exit
            log::info!("Joystick thread: exited polling loop");
        }
    });

    (evt_rx, running, handle)
}

#[cfg(test)]
mod tests {

    fn action(setting_id: &'static str) -> InputAction {
        let mut a = default_actions()
            .into_iter()
            .find(|a| a.setting_id == setting_id)
            .expect("action exists");
        a.keyboard = None;
        a.joystick = None;
        a.unmapped = false;
        a
    }

    #[test]
    fn default_keys_are_not_shared_between_actions_except_the_staged_flippers() {
        // VPX removed the overlap of Service5 with Credit4 and of Service7
        // with VolumeDown; the staged flippers share their key with the main
        // ones on purpose.
        let actions = default_actions();
        let keyed: Vec<&InputAction> = actions
            .iter()
            .filter(|a| a.default_scancode != SDL_SCANCODE_UNKNOWN)
            .collect();
        for (i, a) in keyed.iter().enumerate() {
            for b in &keyed[i + 1..] {
                if a.default_scancode == b.default_scancode {
                    let pair = (a.setting_id, b.setting_id);
                    let staged = matches!(
                        pair,
                        ("LeftFlipper", "LeftStagedFlipper")
                            | ("RightFlipper", "RightStagedFlipper")
                    );
                    assert!(
                        staged,
                        "{} and {} share a default key",
                        a.setting_id, b.setting_id
                    );
                }
            }
        }
    }

    #[test]
    fn service5_and_service7_have_no_default_key_any_more() {
        for id in ["Service5", "Service7"] {
            assert_eq!(
                action(id).default_scancode.0,
                SDL_SCANCODE_UNKNOWN.0,
                "{id}"
            );
        }
        assert_eq!(
            legacy_default_scancode("Service5").map(|s| s.0),
            Some(SDL_SCANCODE_6.0)
        );
        assert_eq!(
            legacy_default_scancode("Service7").map(|s| s.0),
            Some(SDL_SCANCODE_MINUS.0)
        );
        assert!(legacy_default_scancode("LeftFlipper").is_none());
    }

    #[test]
    fn extra_ball_moved_from_b_to_2() {
        let a = action("ExtraBall");
        assert_eq!(a.default_scancode.0, SDL_SCANCODE_2.0);
        assert_eq!(
            legacy_default_scancode("ExtraBall").map(|s| s.0),
            Some(SDL_SCANCODE_B.0)
        );
        assert_eq!(
            mapping_for_save(&a),
            Some(format!("Key;{}", SDL_SCANCODE_2.0))
        );
    }

    #[test]
    fn an_action_with_no_binding_and_no_default_clears_the_ini_value() {
        assert_eq!(mapping_for_save(&action("Service5")).as_deref(), Some(""));
    }

    #[test]
    fn an_untouched_action_is_saved_with_its_vpx_default_key() {
        let a = action("LeftFlipper");
        assert_eq!(
            mapping_for_save(&a),
            Some(format!("Key;{}", a.default_scancode.0))
        );
    }

    #[test]
    fn a_skipped_action_is_saved_as_unmapped_not_as_its_default() {
        let mut a = action("LeftFlipper");
        a.unmapped = true;
        assert_eq!(mapping_for_save(&a).as_deref(), Some(UNMAPPED));
    }

    #[test]
    fn a_binding_made_after_a_skip_wins_over_it() {
        let mut a = action("LeftFlipper");
        a.unmapped = true;
        a.joystick = Some(CapturedInput::JoystickButton {
            device_id: "Pad".into(),
            button: 3,
            name: "Pad Button 3".into(),
        });
        let saved = mapping_for_save(&a).unwrap();
        assert!(saved.starts_with("Pad;3"), "{saved}");
    }

    #[test]
    fn the_unmapped_value_reads_back_as_a_valid_key_mapping_that_never_fires() {
        // Scancode 0 is "no key": it parses in VPX (no "Invalid input
        // mapping" error) and nothing ever presses it.
        assert_eq!(UNMAPPED, "Key;0");
        assert_eq!(SDL_SCANCODE_UNKNOWN.0, 0);
    }
    use super::*;

    // --- joysticks_to_open ---

    #[test]
    fn joysticks_to_open_skips_open_and_failed_pads() {
        // 1 is open, 3 refused to open earlier, 2 and 4 are new.
        assert_eq!(joysticks_to_open(&[1u32, 2, 3, 4], &[1], &[3]), vec![2, 4]);
    }

    #[test]
    fn joysticks_to_open_reopens_a_pad_listed_again_after_vpx() {
        // After the SDL re-init that follows a VPX run nothing is open yet:
        // every listed pad must be tried, the PinOne included.
        assert_eq!(joysticks_to_open(&[7u32], &[], &[]), vec![7]);
        assert!(joysticks_to_open::<u32>(&[], &[], &[]).is_empty());
    }

    // --- CapturedInput::to_mapping_string ---

    #[test]
    fn keyboard_mapping_string() {
        let input = CapturedInput::Keyboard {
            scancode: SDL_SCANCODE_LSHIFT,
            name: "Left Shift".to_string(),
        };
        assert_eq!(
            input.to_mapping_string(),
            format!("Key;{}", SDL_SCANCODE_LSHIFT.0)
        );
    }

    #[test]
    fn joystick_button_mapping_string() {
        let input = CapturedInput::JoystickButton {
            device_id: "SDLJoy_PSC004".to_string(),
            button: 7,
            name: "Button 7".to_string(),
        };
        assert_eq!(input.to_mapping_string(), "SDLJoy_PSC004;7");
    }

    #[test]
    fn axis_rest_quantisation_reads_as_centred() {
        // 0..255 pad resting at 128 -> SDL reports +128, not 0.
        assert_eq!(normalize_axis(128), 0.0);
        assert_eq!(normalize_axis(-128), 0.0);
        assert_eq!(normalize_axis(0), 0.0);
        // A real nudge still gets through, unscaled.
        assert!(normalize_axis(16000) > 0.48);
        assert!((normalize_axis(32767) - 1.0).abs() < 1e-6);
        assert!(normalize_axis(-16000) < -0.48);
    }

    #[test]
    fn joystick_axis_mapping_string() {
        let input = CapturedInput::JoystickAxis {
            device_id: "SDLJoy_ABC".to_string(),
            axis: 2,
            name: "Axis 2".to_string(),
        };
        assert_eq!(input.to_mapping_string(), "SDLJoy_ABC;2");
    }

    // --- CapturedInput::display_name ---

    #[test]
    fn display_name_keyboard() {
        let input = CapturedInput::Keyboard {
            scancode: SDL_SCANCODE_A,
            name: "A".to_string(),
        };
        assert_eq!(input.display_name(), "A");
    }

    #[test]
    fn display_name_joystick() {
        let input = CapturedInput::JoystickButton {
            device_id: "dev".to_string(),
            button: 0,
            name: "Start Button".to_string(),
        };
        assert_eq!(input.display_name(), "Start Button");
    }

    // --- default_actions ---

    #[test]
    fn default_actions_has_essential_and_advanced() {
        let actions = default_actions();
        assert!(!actions.is_empty());
        let essential_count = actions.iter().filter(|a| a.essential).count();
        let advanced_count = actions.iter().filter(|a| !a.essential).count();
        assert!(
            essential_count >= 10,
            "expected >=10 essential actions, got {essential_count}"
        );
        assert!(
            advanced_count >= 10,
            "expected >=10 advanced actions, got {advanced_count}"
        );
    }

    #[test]
    fn default_actions_all_have_setting_id() {
        for action in default_actions() {
            assert!(!action.setting_id.is_empty(), "action has empty setting_id");
        }
    }

    #[test]
    fn default_actions_none_have_mapping() {
        for action in default_actions() {
            assert!(
                action.keyboard.is_none() && action.joystick.is_none(),
                "{} should have no mapping by default",
                action.setting_id
            );
        }
    }

    // --- effective_scancode ---

    #[test]
    fn effective_scancode_default() {
        let action = InputAction {
            setting_id: "Test",
            label: "test",
            default_scancode: SDL_SCANCODE_A,
            essential: true,
            keyboard: None,
            joystick: None,
            unmapped: false,
        };
        assert!(effective_scancode(&action) == SDL_SCANCODE_A);
    }

    #[test]
    fn effective_scancode_with_keyboard_mapping() {
        let action = InputAction {
            setting_id: "Test",
            label: "test",
            default_scancode: SDL_SCANCODE_A,
            essential: true,
            keyboard: Some(CapturedInput::Keyboard {
                scancode: SDL_SCANCODE_B,
                name: "B".to_string(),
            }),
            joystick: None,
            unmapped: false,
        };
        assert!(effective_scancode(&action) == SDL_SCANCODE_B);
    }

    #[test]
    fn effective_scancode_ignores_joystick_slot() {
        // A joystick binding lives in its own slot: the keyboard side still
        // falls back to the default scancode (both are active in VPX).
        let action = InputAction {
            setting_id: "Test",
            label: "test",
            default_scancode: SDL_SCANCODE_A,
            essential: true,
            keyboard: None,
            joystick: Some(CapturedInput::JoystickButton {
                device_id: "dev".to_string(),
                button: 0,
                name: "B0".to_string(),
            }),
            unmapped: false,
        };
        assert!(effective_scancode(&action) == SDL_SCANCODE_A);
    }

    // --- find_conflicts ---

    #[test]
    fn find_conflicts_no_conflicts() {
        let actions = vec![
            InputAction {
                setting_id: "A",
                label: "a",
                default_scancode: SDL_SCANCODE_A,
                essential: true,
                keyboard: None,
                joystick: None,
                unmapped: false,
            },
            InputAction {
                setting_id: "B",
                label: "b",
                default_scancode: SDL_SCANCODE_B,
                essential: true,
                keyboard: None,
                joystick: None,
                unmapped: false,
            },
        ];
        assert!(find_conflicts(&actions).is_empty());
    }

    #[test]
    fn find_conflicts_detects_default_conflict() {
        let actions = vec![
            InputAction {
                setting_id: "A",
                label: "a",
                default_scancode: SDL_SCANCODE_LSHIFT,
                essential: true,
                keyboard: None,
                joystick: None,
                unmapped: false,
            },
            InputAction {
                setting_id: "B",
                label: "b",
                default_scancode: SDL_SCANCODE_LSHIFT,
                essential: true,
                keyboard: None,
                joystick: None,
                unmapped: false,
            },
        ];
        let conflicts = find_conflicts(&actions);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0], (0, 1));
    }

    #[test]
    fn find_conflicts_unknown_scancode_not_conflicting() {
        let actions = vec![
            InputAction {
                setting_id: "A",
                label: "a",
                default_scancode: SDL_SCANCODE_UNKNOWN,
                essential: false,
                keyboard: None,
                joystick: None,
                unmapped: false,
            },
            InputAction {
                setting_id: "B",
                label: "b",
                default_scancode: SDL_SCANCODE_UNKNOWN,
                essential: false,
                keyboard: None,
                joystick: None,
                unmapped: false,
            },
        ];
        assert!(find_conflicts(&actions).is_empty());
    }

    #[test]
    fn find_conflicts_with_mapped_override() {
        let actions = vec![
            InputAction {
                setting_id: "A",
                label: "a",
                default_scancode: SDL_SCANCODE_A,
                essential: true,
                keyboard: Some(CapturedInput::Keyboard {
                    scancode: SDL_SCANCODE_Z,
                    name: "Z".to_string(),
                }),
                joystick: None,
                unmapped: false,
            },
            InputAction {
                setting_id: "B",
                label: "b",
                default_scancode: SDL_SCANCODE_Z,
                essential: true,
                keyboard: None,
                joystick: None,
                unmapped: false,
            },
        ];
        let conflicts = find_conflicts(&actions);
        assert_eq!(conflicts.len(), 1);
    }

    #[test]
    fn find_conflicts_keyboard_default_stays_active_alongside_joystick() {
        // Both slots are live in VPX (`joy | Key;A`): assigning a joystick
        // button no longer masks a keyboard-default clash.
        let actions = vec![
            InputAction {
                setting_id: "A",
                label: "a",
                default_scancode: SDL_SCANCODE_A,
                essential: true,
                keyboard: None,
                joystick: Some(CapturedInput::JoystickButton {
                    device_id: "dev".to_string(),
                    button: 0,
                    name: "B0".to_string(),
                }),
                unmapped: false,
            },
            InputAction {
                setting_id: "B",
                label: "b",
                default_scancode: SDL_SCANCODE_A,
                essential: true,
                keyboard: None,
                joystick: None,
                unmapped: false,
            },
        ];
        assert_eq!(find_conflicts(&actions).len(), 1);
    }

    #[test]
    fn find_conflicts_detects_same_joystick_button() {
        let actions = vec![
            InputAction {
                setting_id: "A",
                label: "a",
                default_scancode: SDL_SCANCODE_A,
                essential: true,
                keyboard: None,
                joystick: Some(CapturedInput::JoystickButton {
                    device_id: "dev".to_string(),
                    button: 3,
                    name: "B3".to_string(),
                }),
                unmapped: false,
            },
            InputAction {
                setting_id: "B",
                label: "b",
                default_scancode: SDL_SCANCODE_B,
                essential: true,
                keyboard: None,
                joystick: Some(CapturedInput::JoystickButton {
                    device_id: "dev".to_string(),
                    button: 3,
                    name: "B3".to_string(),
                }),
                unmapped: false,
            },
        ];
        assert_eq!(find_conflicts(&actions).len(), 1);
    }

    #[test]
    fn find_conflicts_different_joystick_buttons_ok() {
        let actions = vec![
            InputAction {
                setting_id: "A",
                label: "a",
                default_scancode: SDL_SCANCODE_A,
                essential: true,
                keyboard: None,
                joystick: Some(CapturedInput::JoystickButton {
                    device_id: "dev".to_string(),
                    button: 3,
                    name: "B3".to_string(),
                }),
                unmapped: false,
            },
            InputAction {
                setting_id: "B",
                label: "b",
                default_scancode: SDL_SCANCODE_B,
                essential: true,
                keyboard: None,
                joystick: Some(CapturedInput::JoystickButton {
                    device_id: "dev".to_string(),
                    button: 4,
                    name: "B4".to_string(),
                }),
                unmapped: false,
            },
        ];
        assert!(find_conflicts(&actions).is_empty());
    }

    // --- egui_key_to_scancode ---

    #[test]
    fn egui_key_letters() {
        assert!(egui_key_to_scancode(egui::Key::A) == Some(SDL_SCANCODE_A));
        assert!(egui_key_to_scancode(egui::Key::Z) == Some(SDL_SCANCODE_Z));
    }

    #[test]
    fn egui_key_numbers() {
        assert!(egui_key_to_scancode(egui::Key::Num0) == Some(SDL_SCANCODE_0));
        assert!(egui_key_to_scancode(egui::Key::Num9) == Some(SDL_SCANCODE_9));
    }

    #[test]
    fn egui_key_special() {
        assert!(egui_key_to_scancode(egui::Key::Escape) == Some(SDL_SCANCODE_ESCAPE));
        assert!(egui_key_to_scancode(egui::Key::Enter) == Some(SDL_SCANCODE_RETURN));
        assert!(egui_key_to_scancode(egui::Key::Space) == Some(SDL_SCANCODE_SPACE));
    }

    #[test]
    fn egui_key_function_keys() {
        assert!(egui_key_to_scancode(egui::Key::F1) == Some(SDL_SCANCODE_F1));
        assert!(egui_key_to_scancode(egui::Key::F12) == Some(SDL_SCANCODE_F12));
    }

    #[test]
    fn egui_key_unmapped_returns_none() {
        assert!(egui_key_to_scancode(egui::Key::Insert).is_none());
    }

    // --- egui_modifiers_to_scancode ---

    #[test]
    fn modifiers_shift_only() {
        let m = egui::Modifiers {
            shift: true,
            ctrl: false,
            alt: false,
            ..Default::default()
        };
        assert!(egui_modifiers_to_scancode(&m) == Some(SDL_SCANCODE_LSHIFT));
    }

    #[test]
    fn modifiers_ctrl_only() {
        let m = egui::Modifiers {
            ctrl: true,
            shift: false,
            alt: false,
            ..Default::default()
        };
        assert!(egui_modifiers_to_scancode(&m) == Some(SDL_SCANCODE_LCTRL));
    }

    #[test]
    fn modifiers_alt_only() {
        let m = egui::Modifiers {
            alt: true,
            shift: false,
            ctrl: false,
            ..Default::default()
        };
        assert!(egui_modifiers_to_scancode(&m) == Some(SDL_SCANCODE_LALT));
    }

    #[test]
    fn modifiers_multiple_returns_none() {
        let m = egui::Modifiers {
            shift: true,
            ctrl: true,
            alt: false,
            ..Default::default()
        };
        assert!(egui_modifiers_to_scancode(&m).is_none());
    }

    #[test]
    fn modifiers_none_returns_none() {
        let m = egui::Modifiers::default();
        assert!(egui_modifiers_to_scancode(&m).is_none());
    }

    // --- Known VPX default key conflicts ---

    #[test]
    fn default_actions_have_no_conflicts() {
        // Flipper/StagedFlipper sharing the same shift key is intentional
        // on a pincab (staged flippers are literally a second switch on
        // the same flipper button stack): `is_intentional_collision` filters
        // those out. The two real overlaps VPX used to ship (VolumeDown and
        // Service7 on `-`, Credit4 and Service5 on `6`) were removed upstream
        // ("Don't overlay mapping for extended service & volume buttons"),
        // and PinReady's defaults follow, so nothing is reported any more.
        let actions = default_actions();
        let conflicts = find_conflicts(&actions);
        let names: Vec<(&str, &str)> = conflicts
            .iter()
            .map(|&(i, j)| (actions[i].setting_id, actions[j].setting_id))
            .collect();
        assert!(names.is_empty(), "unexpected default conflicts: {names:?}");
    }
}
