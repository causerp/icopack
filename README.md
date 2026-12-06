# icopack

**One SVG in. Every icon out.**

`icopack` is a small, fast CLI that turns a single SVG into the icon formats an
application actually ships: a Windows multi-size `.ico`, a macOS `.icns`, and
optimized PNGs for Linux and the web. PNG payloads are run through
[oxipng](https://crates.io/crates/oxipng) with its strongest **lossless
optimization** by default, so the result is as small as we can reasonably
make it without changing a pixel.

It also round-trips: pull an `.ico` apart into a folder of PNGs, replace one of
them with a completely different image, and pack the folder back into an
`.ico`. Sizes are read from the **pixels**, never from filenames. The same core
powers a separate `icopack-gui` window with drag/drop, previews, and progress.

> Status: v1.0.0. The CLI and the `icopack-gui` desktop window are implemented;
> both share the same core, routing, size rules, optimization settings, and
> progress stages.

![icopack-gui main window](docs/screenshots/main-window.png)

*The desktop app: source, output format, preview, size grid, plan, and progress
in one window.*

---

## Why another icon tool?

Most SVG-to-icon tools stop at one format, write unoptimized PNGs inside the
container, or trust file names like `icon-48x48.png` when packing a folder.
`icopack` does three things differently:

1. **One command, correct defaults.** `icopack icon.svg icon.ico` already
   produces a usable Windows icon with the common shell sizes.
2. **Small output is the default.** Every PNG is losslessly recompressed with
   oxipng, including the PNG entries embedded in `.ico` and `.icns`.
3. **Pixels are the source of truth.** Folder → ICO decodes each image and uses
   its real dimensions. Rename files however you like.

---

## Install

```shell
cargo install --path crates/icopack-cli
```

Or build the release binary exactly as the project intends:

```shell
RUSTC_BOOTSTRAP=1 cargo build --release --config ./.cargo/release.toml
# target/release/icopack
```

Requires Rust 1.95 or newer (edition 2024), the `rust-src` component, and the
release config in `.cargo/release.toml`. `RUSTC_BOOTSTRAP=1` lets stable rustc
use the config's `build-std` and `panic-immediate-abort` settings.

GitHub releases are split so you download only what you need:

- **CLI only** — `icopack`, static musl on Linux, no GUI dependencies.
- **GUI only** — `icopack-gui`; it includes the CLI logic internally, so you do
  not need the CLI package. Linux GUI builds use glibc because winit loads X11
  at runtime.
- **Linux AppImage** — GUI only, with desktop entry and icon. AppImages are
  not UPX-compressed.

| Platform | CLI package | GUI package |
|---|---|---|
| Linux x86_64 / aarch64 | `.tar.gz`, static musl, UPX-compressed | `.tar.gz`, glibc, UPX-compressed, plus `.AppImage.zip` |
| Windows x86_64 / aarch64 | portable `.zip`, UPX-compressed | portable `.zip`, UPX-compressed |
| macOS ARM64 | `.tar.gz` | `.zip` with `icopack.app` |

Windows binaries are cross-built on Linux. Linux ARM builds natively on an
ARM64 Ubuntu runner, and the macOS build uses an Apple Silicon runner. The CLI
is static musl; the GUI uses glibc because its X11 backend needs `dlopen`.
macOS binaries are left uncompressed because UPX does not reliably support
arm64 Mach-O.

Every package includes `README.md` and `License.txt`. The AppImage zip contains
`icopack.AppImage` (executable), `README.md`, and `License.txt`.

The Windows executable embeds its app icon. Linux GUI archives include
`share/applications/icopack.desktop` and a hicolor icon; the AppImage embeds
the same files. The macOS GUI package contains `icopack.app` with an
`icopack.icns` Dock icon.

The AppImage is Type 2. It needs FUSE 2, or run it with
`--appimage-extract-and-run` on systems without `libfuse2`.

---

## Quick start

```sh
# The base case: a Windows icon with the common sizes.
icopack icon.svg icon.ico

# macOS.
icopack icon.svg icon.icns

# One Linux/web-sized PNG.
icopack icon.svg icon-512.png --size 512

# Everything at once: .ico, .icns, and a flat set of PNGs.
icopack icon.svg dist/
```

With no output path, the input name is reused:

```sh
icopack icon.svg        # writes icon.ico
```

---

## Usage

```text
icopack [OPTIONS] <INPUT> [OUTPUT]
```

`INPUT` may be an SVG/SVGZ file, an `.ico` file, a PNG/JPEG/GIF/WebP image, or
a folder of PNGs.

SVG support includes text with system fonts, embedded SVG images, embedded
PNG/JPEG/GIF/WebP raster images, and gzip-compressed `.svgz` input. SVG
`@font-face` is not supported; text uses the system font database.

`OUTPUT` may be a file (`.ico`, `.icns`, `.png`) or a folder.

### Options

| Option | Meaning |
| --- | --- |
| `-s, --sizes <PX,...>` | Explicit ICO/ICNS sizes. Defaults vary by format. |
| `--size <PX>` | Side length for an SVG → `.png` output. Default: `1024`. |
| `--win-profile <PROFILE>` | ICO size profile: `minimal`, `classic`, `compact` (default), `8-grid`, `modern`. |
| `--mac-profile <PROFILE>` | ICNS size profile: `app` (default), `extended`, `menu`. |
| `--zopfli` | Explicitly select the strongest lossless preset (a no-op for scripts). |
| `--fast` | Use a faster lossless preset. Larger PNGs. |
| `--no-optimize` | Skip oxipng entirely. Fastest, largest. |
| `--progress <MODE>` | Terminal progress bars: `auto` (TTY only), `always`, `never`. |
| `-h, --help` | Short help, plus the platform quick guide. |
| `--help` | Full help, with paths and copy-paste commands. |
| `-V, --version` | Print the version. |

Sizes are deduplicated and sorted. ICO sizes must be in `1..=256`; ICNS
supports `16,18,24,32,36,48,64,128,256,512,1024`. When `--sizes` is omitted,
the selected profile decides. `--sizes` overrides the profile. Profiles are
mutually exclusive; there are no additive size flags.

`--size` is rejected for folder and ICO input, where the pixels already decide
the size.

### Windows size profiles

| Profile | Sizes | Use |
| --- | --- | --- |
| `minimal` | `16,24,32,48,256` | Microsoft’s bare minimum. Smallest modern ICO. |
| `classic` | `16,32,48,256` | Vista/7 standard shell set. |
| `compact` *(default)* | `16,24,32,48,64,128,256` | Practical general-purpose set. |
| `8-grid` | `8,16,24,32,40,48,64,80,96,128,192,256` | Only multiples of 8, curated to useful sizes. |
| `modern` | `16,20,24,30,32,36,40,48,60,64,72,80,96,128,256` | Microsoft’s full scale table plus 128. |

The `modern` set covers context menus/title bars/tray (16–64 px across scale
factors), taskbar/search/all-apps (24–96), and Start pins (32–256). See
[Microsoft’s icon size guidance](https://learn.microsoft.com/en-us/windows/apps/design/iconography/app-icon-construction).

The `8-grid` set is deliberately not every multiple of 8 — that would be 32
entries and mostly unused. It keeps the useful 8 px steps plus the common 40,
80, 96, 128, 192, and 256 sizes.

### macOS size profiles

| Profile | Sizes | Use |
| --- | --- | --- |
| `app` *(default)* | `16,32,64,128,256,512,1024` | Complete Apple app-icon set; 11 ICNS chunks. |
| `extended` | `16,18,24,32,36,48,64,128,256,512,1024` | App icon plus menu-bar/notification slots. |
| `menu` | `18,24,36,48` | Only the extra menu-bar/notification slots. |

The `app` profile is already the **complete macOS app-icon set** — the 1x/2x
iconset pairs, written as the standard `icp4`/`icp5`/`icp6`/`ic07`/`ic08`/
`ic09`/`ic10` and `@2x` slots. There is no meaningful “minimal” app-icon set.

The `extended` and `menu` profiles add the `icsb`, `sb24`, `icsB`, and `SB24`
slots. These are for menu bar/notification-style icons, not a normal app icon;
most apps do not need them. See the
[rust-icns type support](https://docs.rs/icns/latest/icns/) for the OSType
mapping.

### How the output is chosen

| Input | Output | What happens |
| --- | --- | --- |
| `.svg` | `*.ico` | Multi-size ICO (default sizes, or `--sizes`). |
| `.svg` | `*.icns` | ICNS with the macOS icon set. |
| `.svg` | `*.png` | One PNG at `--size` (default 1024). |
| `.svg` | folder | Bundle: `.ico`, `.icns`, and flat PNGs. |
| `.ico` | folder | Extract every entry to `<stem>-<W>x<H>.png`. |
| `.ico` | `*.ico` | Decode, re-optimize, and rewrite the same icon. |
| `.ico` | `*.png` | Extract the only entry (use a folder if there are several). |
| folder | `*.ico` | Pack every PNG; sizes come from pixels. |
| `.png` | `*.ico` | One-entry ICO from that image. |
| `.png` | `*.png` | Re-encode and optimize the PNG. |
| `.jpg` / `.jpeg` / `.gif` / `.webp` | `*.ico` | One-entry ICO from the first frame. |
| `.jpg` / `.jpeg` / `.gif` / `.webp` | `*.png` | Decode and convert to an optimized PNG. |

Anything else is rejected with a short explanation. The input format is
sniffed from the file contents first, so a renamed file still works.

Exit codes: `0` success, `1` conversion error, `2` command-line usage error.

### Default output paths

| Input | No `OUTPUT` given | Result |
| --- | --- | --- |
| `assets/icon.svg` | `assets/icon.ico` | ICO beside the source. |
| `assets/icon.png` | `assets/icon.ico` | ICO beside the source. |
| `assets/photo.jpg` | `assets/photo.ico` | ICO beside the source. |
| `assets/icon.ico` | `assets/icon/` | Folder of extracted PNGs. |
| `assets/icons/` | `assets/icons.ico` | ICO beside the folder. |

### The bundle

`icopack icon.svg dist/` writes:

```text
dist/
├── icon.ico              # Windows
├── icon.icns             # macOS
├── icon-16.png
├── icon-22.png
├── icon-24.png
├── icon-32.png
├── icon-48.png
├── icon-64.png
├── icon-96.png
├── icon-128.png
├── icon-256.png
├── icon-512.png
└── icon-1024.png
```

Every PNG is optimized once and reused inside the `.ico` and `.icns`, so the
same bytes are not compressed twice.

---

## Platform quick guide

### Windows — `.ico`

`icopack icon.svg icon.ico`

The default entries are 16, 24, 32, 48, 64, 128, and 256 pixels. Windows picks
the closest size for the shell, Alt-Tab, taskbar, and high-DPI displays. Add
`--win-profile modern` for the full scale-factor table.

- Put the file wherever your build system expects the application icon
  (`icon.ico` at the crate root is common for Rust apps using `winres` or
  `embed-resource`; many frameworks accept a path directly).
- The ICO contains PNG entries, which Windows Vista and newer understand. A
  256×256 entry is the largest the ICO format can describe.
- **BMP entries?** Not by default. Windows Vista (2007) and newer read PNG
  entries. Legacy BMP entries matter for pre-Vista or very old shell/extractor
  code, but they add size (roughly 3.6 KiB for 16/32 px) and, at 8 bpp, throw
  away full alpha. Keeping PNG-only is the better default; an opt-in
  `--legacy-ico` is on the roadmap if you need it.

### macOS — `.icns`

`icopack icon.svg icon.icns`

The generated `.icns` contains the Retina-aware app-icon set: 16, 32, 64, 128,
256, 512, and 1024 pixel images, stored as PNG chunks in the standard
`icp4`/`icp5`/`icp6`/`ic07`/`ic08`/`ic09`/`ic10` and `@2x` slots. Add
`--mac-profile extended` for the extra 18/24/36/48 menu bar/notification slots.

- Put it in `MyApp.app/Contents/Resources/icon.icns`.
- Point `Info.plist` at it with
  `<key>CFBundleIconFile</key><string>icon.icns</string>` (the `.icns`
  extension is optional there).
- Alternatively, `icopack icon.svg icon.png --size 1024` gives you the master
  PNG if your bundler builds the iconset itself.

### Linux — PNG (and an SVG for scalable)

`icopack icon.svg dist/` then copy the sizes you need, or:

```sh
icopack icon.svg icon-512.png --size 512
```

The freedesktop icon theme layout is:

```text
/usr/share/icons/hicolor/16x16/apps/<app-id>.png
/usr/share/icons/hicolor/22x22/apps/<app-id>.png
/usr/share/icons/hicolor/24x24/apps/<app-id>.png
/usr/share/icons/hicolor/32x32/apps/<app-id>.png
/usr/share/icons/hicolor/48x48/apps/<app-id>.png
/usr/share/icons/hicolor/64x64/apps/<app-id>.png
/usr/share/icons/hicolor/96x96/apps/<app-id>.png
/usr/share/icons/hicolor/128x128/apps/<app-id>.png
/usr/share/icons/hicolor/256x256/apps/<app-id>.png
/usr/share/icons/hicolor/512x512/apps/<app-id>.png
/usr/share/icons/hicolor/scalable/apps/<app-id>.svg
```

Use your application ID (for example `com.example.myapp`) as `<app-id>`, and
point the desktop entry at it:

```ini
[Desktop Entry]
Icon=com.example.myapp
```

For a per-user install, the same tree works under
`~/.local/share/icons/hicolor/…`. The bundle's flat `icon-<size>.png` files
map onto these directories once you rename `<stem>` to your application ID.

### Web (bonus)

The bundle's 32, 48, and 512 PNGs cover the usual favicon/manifest slots. If
you need a separate 192 px icon, generate one with
`icopack icon.svg icon-192.png --size 192`. `icopack icon.svg favicon.ico` also
works for a classic multi-size favicon.

---

## ICO ↔ folder: the round-trip Swiss Army knife

### Extract

```sh
icopack icon.ico png/
```

```text
png/
├── icon-16x16.png
├── icon-24x24.png
├── icon-32x32.png
├── icon-48x48.png
├── icon-64x64.png
├── icon-128x128.png
└── icon-256x256.png
```

PNG entries are kept verbatim and re-optimized losslessly; BMP entries from
older tools are decoded and converted. Both kinds are supported.

### Pack

```sh
icopack png/ icon.ico
```

The rules are intentionally pixel-first:

- **Dimensions come from the decoded image**, not the filename. Rename
  `icon-32x32.png` to `holiday.png` and it is still a 32×32 entry.
- Images larger than 256 px are downscaled to 256 px (the ICO maximum) with a
  warning.
- Non-square images are fitted into a transparent square canvas, preserving
  aspect ratio and centering the artwork.
- If two files resolve to the same size, the later file (in sorted filename
  order) wins and a warning names both files.
- Only PNG input is supported for folder packing today. Extracted folders are
  all PNG, so the normal round-trip just works.

### Swap one size for fun

```sh
icopack icon.ico png/
cp ~/pictures/banana.png png/icon-48x48.png
icopack png/ icon.ico
```

The 48×48 slot now contains the banana. If the replacement is 300×200, it is
downscaled and centered as a 256×256 entry; the warning tells you that
happened.

---

## PNG optimization

Every PNG is optimized losslessly. The default is the strongest preset; use
`--fast` when you would rather trade a few bytes for speed:

```sh
icopack icon.svg icon.ico             # strongest lossless preset
icopack icon.svg icon.ico --zopfli    # explicitly the same default
icopack icon.svg icon.ico --fast      # faster, lighter preset
icopack icon.svg icon.ico --no-optimize
```

- The encoder writes RGBA PNGs, then oxipng performs a lossless recompression.
- The optimized bytes are embedded directly in `.ico` and `.icns`; they are
  never re-encoded by a container writer.
- `--fast` is the right choice while iterating on artwork. `--no-optimize` is
  for debugging and maximum speed.
- The strongest preset costs more as images grow: the 512 and 1024 px macOS
  layers are where a default run spends most of its time. A full bundle can
  take a minute or more; use `--fast` when you do not need the last few
  percent.
- Optimization is lossless. The tool does not resize, quantize, or discard
  alpha unless a size constraint (ICO's 256 px limit) requires it.

## Release build

The project ships one release configuration. Build it with:

```sh
RUSTC_BOOTSTRAP=1 cargo build --release --config ./.cargo/release.toml
```

`.cargo/release.toml` overlays the release profile with `build-std` and
`panic = "immediate-abort"`. `RUSTC_BOOTSTRAP=1` enables those unstable settings
on stable rustc, and the `rust-src` component must be installed. There is no
separate small-binary profile.

The release settings are independent of the PNG optimizer; `--fast` and
`--zopfli` are per-run choices. The GUI lives in a separate binary so egui
never inflates the CLI.

---

## GUI

`icopack-gui` is a separate binary, not a feature bolted onto the CLI. It uses
eframe, `egui-kit` from a pinned git revision, and `rfd`. Release Windows
builds use the GUI subsystem, so starting the app does not open a console
window.

![icopack-gui main window](docs/screenshots/main-window.png)

*The main window with an icon preview and ICO output selected.*

```sh
icopack-gui                              # window, empty
icopack-gui --gui                        # same
icopack-gui --gui icon.svg dist/         # window prefilled; does not auto-run
icopack-gui icon.svg dist/               # CLI only; no window
```

The window has:

- an open/drag area and native file/folder pickers;
- the same output formats, Windows/macOS profile comboboxes, custom size list,
  and optimizer choice as the CLI;
- checkerboard previews in a fixed viewport: native pixels when they fit,
  scaling down only past 420 px, so the layout does not move between sizes;
- the output plan, entry table, and folder-pack warnings;
- a live progress bar with stage, size, speed, and Cancel; cancellation stops
  waiting immediately, though an in-flight compression pass may finish in
  the background;
- a theme picker, a tri-state System/Dark/Light theme button (System follows
  the OS within the current theme family), and a language selector;
- a **Reset defaults** button for the CLI options;
- a **Copy CLI** button that copies the equivalent `icopack …` command.

Preview rendering is unoptimized so it stays responsive; final byte sizes and
the file list are shown after the pack finishes. The window and header icon are
rendered from `assets/icon.svg` through the core.

`--gui` with flags but no source also works: the window opens with the profile,
optimizer, theme, or language prefilled, ready for you to drop a file and press
Pack.

### Local configuration

`icopack-gui` reads and writes `icopack.json` next to the running AppImage or
macOS `.app` bundle; other builds use the current working directory. If that
directory is not writable, nothing is saved and defaults remain.

It stores the theme and theme family, language, profiles, optimizer, sizes,
picker directory, and window position. Source and output paths are not
persisted.

### Themes and languages

The header has a tri-state **System / Dark / Light** button and a theme
combobox with concrete themes grouped by dark/light. The combobox has no
OS-default entry. System follows the OS within the current theme family;
every built-in theme now has a light/dark partner. Fusion Dark and Fusion
Light are fixed; the registry API can add custom themes and remove any
non-Fusion theme. Custom themes without a partner fall back to Fusion.

Translations live in `crates/icopack-gui/locales/*.json`, are embedded with
`include_str!`, and are parsed once at startup. Keys are sorted
alphabetically. English is the fallback. The current catalogs are German
(de-DE), English (en-US), Spanish (es-ES), French (fr-FR), Portuguese (pt-BR),
Russian (ru-RU), and Simplified Chinese (zh-CN). Adding a language means
adding a JSON file and one `Language` entry.

---

## Architecture

Three crates:

- `icopack-core` — SVG rendering, PNG/ICO/ICNS writing, optimization, progress,
  and pixel-derived folder packing. No clap or egui.
- `icopack-cli` — clap types, routing, reports, and terminal progress.
- `icopack-gui` — eframe/egui window, sharing the CLI and core code.

The core exposes plain data, so the GUI renders previews and runs the same pack
path without shelling out. Container writers embed optimized PNG bytes
verbatim. The pipeline is memory-only until the final write.

`assets/icon.svg` is the development fixture. `assets/icon.ico` is checked in
and embedded into the Windows GUI by its build script; release CI does not
regenerate it. Regenerate it manually if the SVG changes:

```sh
cargo run -p icopack-cli -- assets/icon.svg assets/icon.ico
```

Build/test commands and detailed module notes live in `AGENTS.md`.

## Roadmap

- [ ] ICNS ↔ folder / `.iconset` round-trip.
- [ ] JPEG/WebP/GIF input for folder packing.
- [ ] Opt-in legacy ICO BMP entries for pre-Vista Windows.
- [ ] Optional SVG optimization (only if the size win justifies the dependency).
- [ ] Shell completions and a man page.
- [ ] Higher-level output presets/trees (`linux/hicolor/...`, macOS `.iconset`).

## Non-goals

- Editing, tracing, or generatively changing the artwork.
- Icon fonts, Android adaptive icons, or full mobile asset catalogs (at least
  not before the core formats are excellent).
- A cloud service. Everything is local and offline.

---

## License

MIT No Attribution. See [License.txt](./License.txt).
