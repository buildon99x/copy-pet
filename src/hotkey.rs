//! The global clipboard-panel hotkey: parsing and display formatting of the
//! persisted spec string (e.g. `"win+shift+v"`, see [`crate::state::Persist`]).
//! Platform-agnostic; the backend owns registration and teardown (ADR-0020).
//! The `win` modifier names the OS super key; the macOS default uses Control.

/// Default panel hotkey: Control+Shift+V on macOS, Win/Super+Shift+V elsewhere.
#[cfg(not(target_os = "macos"))]
pub const DEFAULT: &str = "win+shift+v";
#[cfg(target_os = "macos")]
pub const DEFAULT: &str = "ctrl+shift+v";
/// Fallback when the default cannot be registered (clash with another app).
pub const FALLBACK: &str = "ctrl+shift+v";

/// Safe, always-parseable presets the settings menu cycles through (instead of
/// a free-form rebind UI). The default leads, so cycling from a fresh install
/// advances predictably. Every entry must parse via [`Hotkey::parse`].
#[cfg(not(target_os = "macos"))]
pub const PRESETS: &[&str] = &[DEFAULT, "ctrl+shift+v", "alt+shift+v", "ctrl+shift+c"];
#[cfg(target_os = "macos")]
pub const PRESETS: &[&str] = &[DEFAULT, "win+shift+v", "alt+shift+v", "ctrl+shift+c"];

/// Dedicated queue presets, all distinct from ordinary paste and panel presets.
pub const QUEUE_KEYS: [char; 3] = ['J', 'K', 'L'];

/// Local F-key commands are single presses, distinct from modified shortcuts.
pub fn accept_function_command(ctrl: bool, shift: bool, alt: bool, repeat: bool) -> bool {
    !ctrl && !shift && !alt && !repeat
}

pub fn queue_hotkey(index: u8) -> Hotkey {
    Hotkey {
        ctrl: true,
        alt: true,
        shift: false,
        win: false,
        key: QUEUE_KEYS
            .get(usize::from(index))
            .copied()
            .unwrap_or(QUEUE_KEYS[0]),
    }
}

/// The result of the current registration attempt. Backends unregister the old
/// chord before calling `rebind`; a failure must clear the visible live label.
#[derive(Default)]
pub struct Registration {
    active: Option<Hotkey>,
    fallback: bool,
}
impl Registration {
    pub fn rebind(&mut self, spec: &str, mut register: impl FnMut(Hotkey) -> bool) {
        self.active = None;
        self.fallback = false;
        let wanted = Hotkey::from_spec(spec);
        if register(wanted) {
            self.active = Some(wanted);
            return;
        }
        let fallback = Hotkey::from_spec(FALLBACK);
        if fallback != wanted && register(fallback) {
            self.active = Some(fallback);
            self.fallback = true;
        }
    }
    pub fn label(&self) -> String {
        self.active.map(|hk| hk.display()).unwrap_or_default()
    }
    pub fn fallback(&self) -> bool {
        self.fallback
    }
}

/// The preset after `current` (wrapping). Comparison is on the parsed chord, so
/// case/spacing don't matter; a spec that isn't a preset (e.g. a hand-edited
/// custom chord) cycles to the first preset. An *unparseable* `current` also
/// lands on the first preset — we compare with `parse` (not `from_spec`, which
/// coerces garbage to DEFAULT == PRESETS[0] and would then advance to PRESETS[1],
/// skipping the default).
pub fn next_preset(current: &str) -> &'static str {
    let Some(cur) = Hotkey::parse(current) else {
        return PRESETS[0];
    };
    match PRESETS.iter().position(|p| Hotkey::parse(p) == Some(cur)) {
        Some(i) => PRESETS[(i + 1) % PRESETS.len()],
        None => PRESETS[0],
    }
}

/// What the `win` modifier is called on this OS (display only).
pub fn super_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "CMD"
    } else if cfg!(windows) {
        "WIN"
    } else {
        "SUPER"
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Hotkey {
    pub win: bool,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    /// Uppercase `A..=Z` or `0..=9` (which equals the Win32 virtual-key code).
    pub key: char,
}

impl Hotkey {
    /// Parses `"win+shift+v"`-style specs: any of the modifiers
    /// win/ctrl/shift/alt (at least one) plus one A-Z/0-9 key, joined by
    /// `+`, case- and whitespace-insensitive.
    pub fn parse(spec: &str) -> Option<Hotkey> {
        let mut hk = Hotkey {
            win: false,
            ctrl: false,
            shift: false,
            alt: false,
            key: '\0',
        };
        for part in spec.split('+') {
            match part.trim().to_lowercase().as_str() {
                "win" | "windows" | "super" | "meta" | "cmd" => hk.win = true,
                "ctrl" | "control" => hk.ctrl = true,
                "shift" => hk.shift = true,
                "alt" => hk.alt = true,
                k => {
                    let mut chars = k.chars();
                    let (Some(c), None) = (chars.next(), chars.next()) else {
                        return None;
                    };
                    if !c.is_ascii_alphanumeric() || hk.key != '\0' {
                        return None;
                    }
                    hk.key = c.to_ascii_uppercase();
                }
            }
        }
        let has_mod = hk.win || hk.ctrl || hk.shift || hk.alt;
        (has_mod && hk.key != '\0').then_some(hk)
    }

    /// `spec`, or the default when it does not parse (bad hand-edited file).
    pub fn from_spec(spec: &str) -> Hotkey {
        Hotkey::parse(spec)
            .or_else(|| Hotkey::parse(DEFAULT))
            .expect("DEFAULT must parse")
    }

    /// Human-readable label (panel footer, tray menu): `"WIN+SHIFT+V"` on
    /// Windows, `"CMD+SHIFT+V"` on macOS, `"SUPER+SHIFT+V"` on Linux.
    pub fn display(&self) -> String {
        let mut out = String::new();
        for (on, name) in [
            (self.win, super_name()),
            (self.ctrl, "CTRL"),
            (self.alt, "ALT"),
            (self.shift, "SHIFT"),
        ] {
            if on {
                out.push_str(name);
                out.push('+');
            }
        }
        out.push(self.key);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_function_commands_require_one_unmodified_press() {
        assert!(accept_function_command(false, false, false, false));
        for (ctrl, shift, alt, repeat) in [(true,false,false,false), (false,true,false,false),
            (false,false,true,false), (false,false,false,true)] {
            assert!(!accept_function_command(ctrl, shift, alt, repeat));
        }
    }

    #[test]
    fn registration_policy_reports_failed_rebind_without_stale_label() {
        let mut state = Registration::default();
        state.rebind("ctrl+alt+k", |_| true);
        assert_eq!(state.label(), "CTRL+ALT+K");
        let mut attempts = Vec::new();
        state.rebind("ctrl+shift+c", |chord| {
            attempts.push(chord);
            false
        });
        assert!(state.label().is_empty());
        assert_eq!(attempts[0], Hotkey::from_spec("ctrl+shift+c"));
        assert_eq!(attempts.len(), 2);
        state.rebind("ctrl+shift+c", |chord| chord == Hotkey::from_spec(FALLBACK));
        assert_eq!(state.label(), Hotkey::from_spec(FALLBACK).display());
        assert!(state.fallback());
        state.rebind("ctrl+alt+k", |_| true);
        assert!(!state.fallback());
    }

    #[test]
    fn failed_fallback_is_attempted_only_once() {
        let mut registration = Registration::default();
        let mut attempts = 0;
        registration.rebind(FALLBACK, |_| {
            attempts += 1;
            false
        });
        assert_eq!(attempts, 1);
        assert!(registration.label().is_empty());
        assert!(!registration.fallback());
    }

    #[test]
    fn default_matches_platform_policy() {
        let hk = Hotkey::from_spec(DEFAULT);
        assert!(hk.shift && !hk.alt);
        assert_eq!(hk.ctrl, cfg!(target_os = "macos"));
        assert_eq!(hk.win, !cfg!(target_os = "macos"));
        assert_eq!(hk.key, 'V');
        // the super key is named per OS: WIN / CMD / SUPER
        assert_eq!(
            hk.display(),
            if cfg!(target_os = "macos") {
                "CTRL+SHIFT+V".into()
            } else {
                format!("{}+SHIFT+V", super_name())
            }
        );
        if cfg!(target_os = "macos") {
            assert_eq!(super_name(), "CMD");
        }
    }

    #[test]
    fn fallback_is_ctrl_shift_v() {
        let hk = Hotkey::from_spec(FALLBACK);
        assert!(hk.ctrl && hk.shift && !hk.win);
        assert_eq!(hk.display(), "CTRL+SHIFT+V");
    }

    #[test]
    fn parse_is_forgiving_about_case_and_spaces() {
        let hk = Hotkey::parse(" Super + Shift + b ").unwrap();
        assert!(hk.win && hk.shift);
        assert_eq!(hk.key, 'B');
        assert_eq!(Hotkey::parse("ctrl+alt+9").unwrap().key, '9');
    }

    #[test]
    fn presets_all_parse_and_display() {
        for p in PRESETS {
            let hk = Hotkey::parse(p).unwrap_or_else(|| panic!("preset {p:?} must parse"));
            assert!(!hk.display().is_empty());
        }
        assert_eq!(PRESETS[0], DEFAULT, "the default leads the cycle");
    }

    #[test]
    fn next_preset_cycles_and_wraps() {
        // walk the whole ring and return to the start
        let mut spec = PRESETS[0].to_string();
        for expected in PRESETS.iter().skip(1).chain(std::iter::once(&PRESETS[0])) {
            spec = next_preset(&spec).to_string();
            assert_eq!(&spec.as_str(), expected);
        }
        // comparison is on the parsed chord, not the string spelling
        assert_eq!(next_preset(DEFAULT), PRESETS[1]);
        // an unknown/custom chord jumps to the first preset
        assert_eq!(next_preset("ctrl+alt+k"), PRESETS[0]);
        // an *unparseable* spec also lands on the first preset (the default),
        // not PRESETS[1] — regression for the from_spec-coerces-to-DEFAULT bug.
        for bad in ["garbage", "", "ctrl+", "ctrl+ä"] {
            assert_eq!(next_preset(bad), PRESETS[0], "garbage {bad:?} -> default");
        }
    }

    #[test]
    fn rejects_invalid_specs() {
        for bad in ["", "v", "shift", "ctrl+", "ctrl+vv", "ctrl+ä", "ctrl+s+v"] {
            assert_eq!(Hotkey::parse(bad), None, "{bad:?} must not parse");
        }
        // ...and from_spec falls back to the default instead
        assert_eq!(Hotkey::from_spec("garbage"), Hotkey::from_spec(DEFAULT));
    }
}
