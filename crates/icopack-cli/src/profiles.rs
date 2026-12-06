//! Standard icon-size profiles shared by the CLI and GUI.

use clap::ValueEnum;

/// Windows ICO size profiles.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, ValueEnum)]
pub enum WinProfile {
    /// Microsoft's stated minimum.
    Minimal,
    /// Vista/7 standard shell set.
    Classic,
    /// Practical general-purpose set. Default.
    #[default]
    Compact,
    /// Curated multiples of 8.
    #[value(name = "8-grid")]
    EightGrid,
    /// Microsoft's full scale-factor table plus 128.
    Modern,
}

impl WinProfile {
    /// Every profile, in combobox order.
    pub const ALL: &'static [Self] = &[
        Self::Minimal,
        Self::Classic,
        Self::Compact,
        Self::EightGrid,
        Self::Modern,
    ];

    /// The sizes written to the ICO.
    pub const fn sizes(self) -> &'static [u32] {
        return match self {
            Self::Minimal => &[16, 24, 32, 48, 256],
            Self::Classic => &[16, 32, 48, 256],
            Self::Compact => &[16, 24, 32, 48, 64, 128, 256],
            Self::EightGrid => &[8, 16, 24, 32, 40, 48, 64, 80, 96, 128, 192, 256],
            Self::Modern => &[16, 20, 24, 30, 32, 36, 40, 48, 60, 64, 72, 80, 96, 128, 256],
        };
    }

    /// Stable config/CLI value.
    pub const fn config_value(self) -> &'static str {
        return match self {
            Self::Minimal => "minimal",
            Self::Classic => "classic",
            Self::Compact => "compact",
            Self::EightGrid => "8-grid",
            Self::Modern => "modern",
        };
    }

    /// Parsed from a config value.
    pub fn from_config(value: &str) -> Option<Self> {
        return Self::ALL
            .iter()
            .copied()
            .find(|profile| profile.config_value() == value);
    }

    /// English fallback label.
    pub const fn label(self) -> &'static str {
        return match self {
            Self::Minimal => "Minimal",
            Self::Classic => "Classic",
            Self::Compact => "Compact",
            Self::EightGrid => "8-Grid",
            Self::Modern => "Modern",
        };
    }
}

/// macOS ICNS size profiles.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, ValueEnum)]
pub enum MacProfile {
    /// Complete Apple app-icon iconset. Default.
    #[default]
    #[value(name = "app")]
    AppIcon,
    /// App icon plus menu-bar/notification slots.
    Extended,
    /// Only the 18/24/36/48 menu-bar/notification slots.
    #[value(name = "menu")]
    Menu,
}

impl MacProfile {
    /// Every profile, in combobox order.
    pub const ALL: &'static [Self] = &[Self::AppIcon, Self::Extended, Self::Menu];

    /// The sizes written to the ICNS.
    pub const fn sizes(self) -> &'static [u32] {
        return match self {
            Self::AppIcon => &[16, 32, 64, 128, 256, 512, 1024],
            Self::Extended => &[16, 18, 24, 32, 36, 48, 64, 128, 256, 512, 1024],
            Self::Menu => &[18, 24, 36, 48],
        };
    }

    /// Stable config/CLI value.
    pub const fn config_value(self) -> &'static str {
        return match self {
            Self::AppIcon => "app",
            Self::Extended => "extended",
            Self::Menu => "menu",
        };
    }

    /// Parsed from a config value.
    pub fn from_config(value: &str) -> Option<Self> {
        return Self::ALL
            .iter()
            .copied()
            .find(|profile| profile.config_value() == value);
    }

    /// English fallback label.
    pub const fn label(self) -> &'static str {
        return match self {
            Self::AppIcon => "App Icon",
            Self::Extended => "App + Extras",
            Self::Menu => "Menu / Notification",
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_are_sorted_unique_and_in_range() {
        for profile in WinProfile::ALL {
            let sizes = profile.sizes();
            assert!(sizes.windows(2).all(|pair| pair[0] < pair[1]));
            assert!(sizes.iter().all(|size| *size > 0 && *size <= 256));
        }
        for profile in MacProfile::ALL {
            let sizes = profile.sizes();
            assert!(sizes.windows(2).all(|pair| pair[0] < pair[1]));
            assert!(sizes.iter().all(|size| *size > 0 && *size <= 1024));
        }
    }

    #[test]
    fn config_values_roundtrip() {
        for profile in WinProfile::ALL {
            assert_eq!(
                WinProfile::from_config(profile.config_value()),
                Some(*profile)
            );
        }
        for profile in MacProfile::ALL {
            assert_eq!(
                MacProfile::from_config(profile.config_value()),
                Some(*profile)
            );
        }
    }

    #[test]
    fn eight_grid_contains_only_multiples_of_eight() {
        assert!(
            WinProfile::EightGrid
                .sizes()
                .iter()
                .all(|size| size % 8 == 0)
        );
    }
}
