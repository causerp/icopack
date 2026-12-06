//! Shared command-line definition.
//!
//! The planned GUI binary reuses this module for the option names, defaults,
//! and conversions. Keep user-facing help here so the guide ships with both
//! binaries.

use std::path::PathBuf;

use anyhow::Result;
use clap::{Args, Parser, ValueEnum};

use icopack_core::{Optimize, normalize_sizes, validate_icns_sizes, validate_ico_sizes};

use crate::profiles::{MacProfile, WinProfile};

const SHORT_GUIDE: &str = "\
FORMATS AT A GLANCE
  Windows  .ico   16,24,32,48,64,128,256 px   app resources / installer
  macOS    .icns  16,32,64,128,256,512,1024   Contents/Resources/icon.icns
  Linux    .png   16..512 px                   /usr/share/icons/hicolor/<N>x<N>/apps/<app-id>.png
                                               scalable: .../hicolor/scalable/apps/<app-id>.svg
  Web      .png   32,48,512 px                 favicon / manifest

QUICK START
  icopack icon.svg icon.ico
  icopack icon.svg icon.icns
  icopack icon.svg icon-512.png --size 512
  icopack icon.svg dist/                       # .ico + .icns + all PNGs

SIZE PROFILES
  --win-profile minimal|classic|compact|8-grid|modern
  --mac-profile app|extended|menu
  compact and app are the defaults.

ROUND-TRIP
  icopack icon.ico png/                        # extract; names are only labels
  icopack png/ icon.ico                        # pack; sizes come from pixels

PNG entries are optimized losslessly with oxipng by default. --zopfli makes
that explicit. Use --fast while iterating, or --no-optimize for raw encoder
output.
";

const LONG_GUIDE: &str = "\
PLATFORM GUIDE

Windows -- .ico
  Sizes:   16,24,32,48,64,128,256 px (compact, default)
  Profiles: minimal, classic, compact, 8-grid, modern
  Command: icopack icon.svg icon.ico
           icopack icon.svg icon.ico --win-profile modern
  Install: use it as your application icon resource or installer icon. There
           is no fixed system path; frameworks such as winres, embed-resource,
           and most GUI toolkits accept a path to the .ico.
  Notes:   the ICO contains PNG entries, supported by Windows Vista and newer.
           A 256x256 entry is the largest the format can describe.

macOS -- .icns
  Sizes:   16,32,64,128,256,512,1024 px (app, default)
  Profiles: app, extended, menu (menu = 18,24,36,48 only)
  Command: icopack icon.svg icon.icns
           icopack icon.svg icon.icns --mac-profile extended
  Install: MyApp.app/Contents/Resources/icon.icns
           Info.plist: CFBundleIconFile = icon.icns
  Notes:   the default seven sizes already cover Apple's complete app-icon
           iconset. Every size is rendered once and reused for @2x slots.

Linux -- PNG (freedesktop hicolor theme)
  Sizes:   16,22,24,32,48,64,96,128,256,512 px
  Command: icopack icon.svg dist/
  Install: /usr/share/icons/hicolor/<N>x<N>/apps/<app-id>.png
           /usr/share/icons/hicolor/scalable/apps/<app-id>.svg
           Desktop entry: Icon=<app-id>
           Per-user: ~/.local/share/icons/hicolor/...
  Notes:   use your application ID (for example com.example.myapp) as <app-id>.

Web -- PNG
  Sizes:   32,48,512 px (add --size 192 for an Android/manifest icon)
  Command: icopack icon.svg icon-512.png --size 512

ALL PLATFORMS AT ONCE
  icopack icon.svg dist/
  icopack icon.svg dist/ --win-profile modern --mac-profile extended
  Writes dist/<name>.ico, dist/<name>.icns, and dist/<name>-<size>.png.

ICO <-> FOLDER
  icopack icon.ico png/        Extract every entry to <name>-<W>x<H>.png.
  icopack png/ icon.ico        Pack PNGs; sizes are decoded from the pixels.
                               Files larger than 256 px are downscaled to 256,
                               and non-square images are centered on a
                               transparent square.

Sizes for folder input cannot be chosen with --sizes: the image pixels decide.

OPTIMIZATION
  Default: strongest lossless preset. --zopfli is an explicit no-op for scripts.
           --fast uses a faster preset but keeps oxipng. --no-optimize skips both.
";

/// Convert one SVG into the icon formats an application ships.
#[derive(Debug, Clone, Parser)]
#[command(
    name = "icopack",
    version,
    about = "Pack one SVG into every icon format your app needs",
    long_about = "Pack one SVG into a Windows .ico, a macOS .icns, and optimized PNGs for \
                  Linux and the web. Also extracts an .ico into a folder of PNGs and packs a \
                  folder back into an .ico, using the image pixels for sizes.",
    after_help = SHORT_GUIDE,
    after_long_help = LONG_GUIDE
)]
pub struct Cli {
    /// Input: .svg, .svgz, .ico, .png, .jpg, .jpeg, .gif, .webp, or a folder of PNGs
    #[arg(value_name = "INPUT")]
    pub input: PathBuf,

    /// Output: .ico, .icns, .png, or a folder (default: derive from input)
    #[arg(value_name = "OUTPUT")]
    pub output: Option<PathBuf>,

    /// Conversion options shared with the planned GUI.
    #[command(flatten)]
    pub options: ConvertOptions,

    /// Progress bars: auto (terminal only), always, never
    #[arg(long, value_enum, default_value_t = ProgressMode::Auto)]
    pub progress: ProgressMode,
}

/// When to draw terminal progress bars.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, ValueEnum)]
pub enum ProgressMode {
    /// Only when stderr is a terminal.
    #[default]
    Auto,
    /// Always draw.
    Always,
    /// Never draw.
    Never,
}

/// Options that are identical in the CLI and the planned GUI.
///
/// The GUI flattens this into its own parser so the option names, size
/// profiles, and defaults are identical in both binaries.
#[derive(Debug, Clone, Default, Args)]
pub struct ConvertOptions {
    /// Explicit ICO/ICNS sizes in pixels, comma-separated
    #[arg(short = 's', long, value_name = "PX,...", value_delimiter = ',')]
    pub sizes: Option<Vec<u32>>,

    /// Side length for an SVG -> .png output [default: 1024]
    #[arg(long, value_name = "PX")]
    pub size: Option<u32>,

    /// ICO size profile [default: compact]
    #[arg(long, value_enum, value_name = "PROFILE")]
    pub win_profile: Option<WinProfile>,

    /// ICNS size profile [default: app]
    #[arg(long, value_enum, value_name = "PROFILE")]
    pub mac_profile: Option<MacProfile>,

    /// Use the strongest lossless preset explicitly
    #[arg(long, conflicts_with_all = ["fast", "no_optimize"])]
    pub zopfli: bool,

    /// Use a faster lossless preset; larger PNGs
    #[arg(long, conflicts_with = "no_optimize")]
    pub fast: bool,

    /// Skip PNG optimization entirely
    #[arg(long)]
    pub no_optimize: bool,
}

impl ConvertOptions {
    /// Resolve the optimizer flags into the shared core type.
    pub fn optimize(&self) -> Optimize {
        if self.zopfli {
            return Optimize::zopfli();
        }
        return Optimize::from_flags(self.fast, self.no_optimize);
    }

    /// The ICO sizes for this invocation.
    ///
    /// `--sizes` overrides the profile. Otherwise `--win-profile` selects the
    /// set, defaulting to Compact.
    pub fn ico_sizes(&self) -> Result<Vec<u32>> {
        let sizes = match &self.sizes {
            Some(sizes) => sizes.clone(),
            None => self.win_profile.unwrap_or_default().sizes().to_vec(),
        };
        let sizes = normalize_sizes(&sizes)?;
        validate_ico_sizes(&sizes)?;
        return Ok(sizes);
    }

    /// The ICNS sizes for a direct `.icns` output.
    ///
    /// `--sizes` overrides the profile. Otherwise `--mac-profile` selects the
    /// set, defaulting to the complete app-icon iconset.
    pub fn icns_sizes(&self) -> Result<Vec<u32>> {
        let sizes = match &self.sizes {
            Some(sizes) => sizes.clone(),
            None => self.mac_profile.unwrap_or_default().sizes().to_vec(),
        };
        let sizes = normalize_sizes(&sizes)?;
        validate_icns_sizes(&sizes)?;
        return Ok(sizes);
    }

    /// The ICNS sizes used by the bundle.
    ///
    /// In a bundle `--sizes` controls the ICO and flat PNG set; the ICNS side
    /// follows `--mac-profile`, defaulting to the app-icon set. This avoids
    /// feeding ICO-only sizes such as 24 into the ICNS writer.
    pub fn bundle_icns_sizes(&self) -> Result<Vec<u32>> {
        let sizes = self.mac_profile.unwrap_or_default().sizes().to_vec();
        let sizes = normalize_sizes(&sizes)?;
        validate_icns_sizes(&sizes)?;
        return Ok(sizes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn requires_an_input() {
        assert!(Cli::try_parse_from(["icopack"]).is_err());
    }

    #[test]
    fn positional_input_and_output_are_optional() {
        let cli = Cli::try_parse_from(["icopack", "icon.svg"]).unwrap();
        assert_eq!(cli.input, PathBuf::from("icon.svg"));
        assert!(cli.output.is_none());
        assert!(cli.options.sizes.is_none());
        assert!(cli.options.size.is_none());
        assert!(cli.options.win_profile.is_none());
        assert!(cli.options.mac_profile.is_none());
        assert!(!cli.options.zopfli);
        assert!(!cli.options.fast);
        assert!(!cli.options.no_optimize);
        assert_eq!(cli.progress, ProgressMode::Auto);
    }

    #[test]
    fn parses_comma_separated_and_repeated_sizes() {
        let cli = Cli::try_parse_from(["icopack", "in.svg", "out.ico", "-s", "16,32", "-s", "256"])
            .unwrap();
        assert_eq!(cli.options.sizes, Some(vec![16, 32, 256]));
    }

    #[test]
    fn fast_and_no_optimize_conflict() {
        assert!(Cli::try_parse_from(["icopack", "in.svg", "--fast", "--no-optimize"]).is_err());
    }

    #[test]
    fn zopfli_is_explicit_and_conflicts_with_other_optimizers() {
        let cli = Cli::try_parse_from(["icopack", "in.svg", "--zopfli"]).unwrap();
        assert!(cli.options.zopfli);
        assert_eq!(
            cli.options.optimize().mode(),
            icopack_core::OptimizeMode::Zopfli
        );
        assert!(Cli::try_parse_from(["icopack", "in.svg", "--zopfli", "--fast"]).is_err());
        assert!(Cli::try_parse_from(["icopack", "in.svg", "--zopfli", "--no-optimize"]).is_err());
    }

    #[test]
    fn profiles_expand_to_the_documented_sets() {
        let cli = Cli::try_parse_from([
            "icopack",
            "in.svg",
            "out.ico",
            "--win-profile",
            "modern",
            "--mac-profile",
            "extended",
        ])
        .unwrap();
        assert_eq!(cli.options.win_profile, Some(WinProfile::Modern));
        assert_eq!(cli.options.mac_profile, Some(MacProfile::Extended));
        assert_eq!(
            cli.options.ico_sizes().unwrap(),
            WinProfile::Modern.sizes().to_vec()
        );
        assert_eq!(
            cli.options.icns_sizes().unwrap(),
            MacProfile::Extended.sizes().to_vec()
        );
        assert_eq!(
            cli.options.bundle_icns_sizes().unwrap(),
            MacProfile::Extended.sizes().to_vec()
        );
    }

    #[test]
    fn parses_every_profile_value() {
        for profile in WinProfile::ALL {
            let cli =
                Cli::try_parse_from(["icopack", "in.svg", "--win-profile", profile.config_value()])
                    .unwrap();
            assert_eq!(cli.options.win_profile, Some(*profile));
            assert_eq!(cli.options.ico_sizes().unwrap(), profile.sizes().to_vec());
        }
        for profile in MacProfile::ALL {
            let cli =
                Cli::try_parse_from(["icopack", "in.svg", "--mac-profile", profile.config_value()])
                    .unwrap();
            assert_eq!(cli.options.mac_profile, Some(*profile));
            assert_eq!(cli.options.icns_sizes().unwrap(), profile.sizes().to_vec());
        }
    }

    #[test]
    fn defaults_are_the_compact_sets() {
        let cli = Cli::try_parse_from(["icopack", "in.svg"]).unwrap();
        assert_eq!(
            cli.options.ico_sizes().unwrap(),
            WinProfile::Compact.sizes().to_vec()
        );
        assert_eq!(
            cli.options.icns_sizes().unwrap(),
            MacProfile::AppIcon.sizes().to_vec()
        );
        assert_eq!(
            cli.options.bundle_icns_sizes().unwrap(),
            MacProfile::AppIcon.sizes().to_vec()
        );
    }

    #[test]
    fn parses_progress_modes() {
        let cli = Cli::try_parse_from(["icopack", "in.svg", "--progress", "never"]).unwrap();
        assert_eq!(cli.progress, ProgressMode::Never);
        let cli = Cli::try_parse_from(["icopack", "in.svg", "--progress", "always"]).unwrap();
        assert_eq!(cli.progress, ProgressMode::Always);
    }

    #[test]
    fn short_help_contains_the_format_guide() {
        let help = Cli::command().render_help().to_string();
        assert!(help.contains("FORMATS AT A GLANCE"));
        assert!(help.contains("SIZE PROFILES"));
        assert!(help.contains("ROUND-TRIP"));
    }

    #[test]
    fn long_help_contains_platform_paths() {
        let help = Cli::command().render_long_help().to_string();
        assert!(help.contains("PLATFORM GUIDE"));
        assert!(help.contains("Contents/Resources/icon.icns"));
        assert!(help.contains("hicolor"));
        assert!(help.contains("CFBundleIconFile"));
        assert!(help.contains("--win-profile"));
        assert!(help.contains("--mac-profile"));
        assert!(help.contains("--zopfli"));
    }
}
