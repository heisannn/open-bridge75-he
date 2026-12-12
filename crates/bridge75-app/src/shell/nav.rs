use gpui_kit::SharedString;
use gpui_kit::assets::IconName;
use rust_i18n::t;

/// A page in the navigation. The order of [`Page::ALL`] is the order in the sidebar.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Overview,
    Trigger,
    Keymap,
    Macros,
    Advanced,
    Socd,
    Monitor,
    Calibration,
    Preferences,
}

impl Page {
    pub const ALL: [Page; 9] = [
        Page::Overview,
        Page::Trigger,
        Page::Keymap,
        Page::Macros,
        Page::Advanced,
        Page::Socd,
        Page::Monitor,
        Page::Calibration,
        Page::Preferences,
    ];

    /// Position in [`Page::ALL`].
    pub fn ix(self) -> usize {
        self as usize
    }

    pub fn label(self) -> SharedString {
        match self {
            Page::Overview => t!("nav.overview"),
            Page::Trigger => t!("nav.trigger"),
            Page::Keymap => t!("nav.keymap"),
            Page::Macros => t!("nav.macros"),
            Page::Advanced => t!("nav.advanced"),
            Page::Socd => t!("nav.socd"),
            Page::Monitor => t!("nav.monitor"),
            Page::Calibration => t!("nav.calibration"),
            Page::Preferences => t!("nav.preferences"),
        }
        .into()
    }

    pub fn icon(self) -> IconName {
        match self {
            Page::Overview => IconName::Keyboard,
            Page::Trigger => IconName::Gauge,
            Page::Keymap => IconName::Command,
            Page::Macros => IconName::ListVideo,
            Page::Advanced => IconName::Layers,
            Page::Socd => IconName::ArrowLeftRight,
            Page::Monitor => IconName::Activity,
            Page::Calibration => IconName::Crosshair,
            Page::Preferences => IconName::Settings,
        }
    }

    /// Whether the page lays out its own scrolling instead of scrolling as a whole.
    pub fn scrolls_itself(self) -> bool {
        matches!(
            self,
            Page::Trigger | Page::Keymap | Page::Macros | Page::Advanced
        )
    }
}
