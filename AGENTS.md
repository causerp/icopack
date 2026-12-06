# AGENTS.md

Guidance for agents working in this repository. Read `README.md` first: it is
the product contract, not just documentation. If code and README disagree, fix
one of them in the same change.

## Project in one paragraph

`icopack` is a small Rust CLI that turns one SVG into a Windows `.ico`, a macOS
`.icns`, and optimized PNGs for Linux/web. It can also extract an `.ico` into a
folder of PNGs and pack a folder back into an `.ico`. Optimization is lossless
and Zopfli is the default. A GUI ships as a separate binary and shares the CLI's
option types and the core conversion code.

## Current status

- CLI, core, and the GUI are complete for v1.0.0.
- `icopack-gui` is a separate binary. Keep egui/eframe out of the CLI binary
  and out of `icopack-core`.
- `assets/icon.ico` is generated from `assets/icon.svg` with `icopack` and
  committed. The GUI build script embeds it into the Windows executable;
  release CI does not regenerate it.
- `egui-kit` is pinned to the git revision
  `800f1b5d4dead8fa4fdbea96f8827854bb52115f`. Do not vendor or edit it
  locally; changes go to the upstream repository and require a new pin.

## Repository map

```text
Cargo.toml                 # workspace, shared deps, release profile
crates/icopack-core/       # rendering + formats; no clap, no egui
crates/icopack-cli/        # clap types, routing, progress, binary `icopack`
crates/icopack-gui/        # eframe/egui window, shares core + cli; build.rs embeds icon
assets/icon.svg            # project icon + development fixture
assets/icon.ico            # generated Windows app icon
assets/icopack.png         # generated Linux/taskbar PNG
assets/icopack.icns        # generated macOS app icon
assets/icopack.desktop     # Linux launcher/taskbar entry
assets/macos/Info.plist    # macOS app bundle metadata
README.md                  # product/CLI/platform contract
AGENTS.md                  # this file
```

## Commands

```sh
cargo build --workspace
cargo run -p icopack-cli -- assets/icon.svg /tmp/icopack-demo.ico
cargo run -p icopack-gui -- --help          # GUI's CLI-delegation path
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
```

Build the release binary with the project release config:

```sh
RUSTC_BOOTSTRAP=1 cargo build --release --config ./.cargo/release.toml
```

The release command builds both `icopack` and `icopack-gui`.

`.cargo/release.toml` overlays the release profile with `build-std` and
`panic = "immediate-abort"`. `RUSTC_BOOTSTRAP=1` enables those unstable settings
on stable rustc, and the `rust-src` component is required. There is no separate
small-binary profile. Keep new dependencies out of the CLI dependency tree if
they are only needed by the GUI.

## Non-negotiable CLI contract

1. The base command stays simple:

   ```sh
   icopack input.svg output.ico
   ```

   It must produce a multi-size ICO with the default sizes, with Zopfli
   optimization, without any extra flags.

2. Positional input/output. Do not introduce required subcommands for the core
   flow. The output extension/path selects the operation:
   - `.svg` / `.svgz` → `.ico` / `.icns` / `.png` / folder (bundle)
   - `.ico` → folder (extract) / `.ico` (repack) / `.png` (single entry)
   - folder → `.ico` (pack; PNG inputs only)
   - `.png` → `.ico` (single entry) / `.png` (optimize)
   - `.jpg` / `.jpeg` / `.gif` / `.webp` → `.ico` / `.png` (first frame)
3. Default sizes:
   - ICO: `16,24,32,48,64,128,256`
   - ICNS: `16,32,64,128,256,512,1024`
   - Bundle PNGs: `16,22,24,32,48,64,96,128,256,512,1024`
   - Single PNG: 1024
4. `--sizes` affects ICO sizes (and is validated for ICNS if used there). It
   must be deduplicated and sorted. `0` is invalid. `--size` is only valid for
   SVG → `.png`; folder and ICO input sizes come from the pixels.
5. Size profiles are exclusive:
   - `--win-profile minimal|classic|compact|8-grid|modern`; default `compact`.
   - `--mac-profile app|extended|menu`; default `app`.
   - `--win-profile` is rejected for `.icns` output; `--mac-profile` is rejected
     for `.ico` output. Both are valid for bundle output.
   - `--sizes` overrides the profile. In a bundle it controls the ICO and flat
     PNGs; ICNS follows `--mac-profile` or the app-icon default.
6. `--zopfli` is an explicit alias for the default optimizer and conflicts
   with `--fast` and `--no-optimize`. `--fast` means "no Zopfli, still
   oxipng". `--no-optimize` means "no oxipng". Zopfli is the default and must
   stay the default.
7. `-h` must include a compact Windows/macOS/Linux quick guide. `--help` must
   include the full guide: formats, sizes, install paths, and copy-paste
   commands. Keep these in the clap help strings so the guide ships with the
   binary.
8. `--progress auto|always|never` controls CLI terminal bars. `auto` only draws
   when stderr is a terminal; `always` forces drawing; `never` keeps stderr
   free of progress output.
9. Exit codes: `0` success, `1` runtime error, `2` clap usage error. Errors go
   to stderr and should name the file and the next action.

## Format invariants

### SVG rendering

- Use `resvg`/`usvg`/`tiny-skia`.
- Load system fonts before parsing. Text in an SVG must render; do not strip
  `<text>` (the project icon uses it). Embedded PNG/JPEG/GIF/WebP images and
  SVGZ input are supported.
- Resolve the generic `sans-serif`/`serif`/`monospace` families to fonts that
  are actually installed. `fontdb` defaults them to Windows names such as
  Arial, and on a minimal Linux system `sans-serif` can otherwise resolve to
  nothing and silently drop text.
- Render into a square canvas, preserve aspect ratio, center the artwork, and
  pad with transparency.
- tiny-skia stores premultiplied alpha. Convert to straight RGBA before
  encoding PNG or writing raw channels.

### PNG

- Encode/decode through the `png` crate directly. Do not add a full `image`
  framework just for PNG.
- Every PNG written by the default path goes through oxipng with
  `Deflater::Zopfli`. That includes:
  - standalone PNGs,
  - PNG entries inside `.ico`,
  - PNG chunks inside `.icns`,
  - PNGs produced by ICO extraction.
- Do not re-encode already-optimized PNGs in the container writer. Write the
  bytes verbatim.

### ICO

- Write the container by hand so optimized PNG bytes can be embedded verbatim.
- Entries are PNG-compressed (Windows Vista+). If legacy BMP entries are added
  later, gate them behind an explicit option and default to off.
- Sizes are `1..=256`; 256 is stored as a dimension byte of `0`.
- Each entry declares 32 bpp, 1 color plane.
- Reading uses the `ico` crate for the directory and BMP entries, but PNG
  entries are read verbatim from the entry data. Do not decode PNG entries
  through `ico`'s image API: it rejects the palette PNGs oxipng routinely
  produces, and decoding would throw away the optimized bytes.
- Extraction names files `<stem>-<W>x<H>.png`; duplicate sizes get `-2`, `-3`,
  etc.
- Folder packing:
  - decode each PNG and use its **pixel dimensions**, never its filename;
  - fit non-square images into a transparent square, preserving aspect ratio;
  - downscale images larger than 256 to 256 with a warning;
  - if two files resolve to the same size, the later sorted filename wins and
    a warning names both files;
  - ignore non-PNG files; error if no PNGs remain.

### ICNS

- Write the container by hand and embed optimized PNG bytes.
- Use the standard PNG-capable OSTypes:
  `icp4`(16), `icp5`(32), `ic11`(32@2x), `icp6`(64), `ic12`(64@2x),
  `ic07`(128), `ic08`(256), `ic13`(256@2x), `ic09`(512), `ic14`(512@2x),
  `ic10`(1024).
- Extra PNG-capable slots: `icsb`(18), `sb24`(24), `icsB`(36), `SB24`(48) are
  used by the `extended`/`menu` macOS profiles; the `app` profile remains the
  seven sizes in `ICNS_DEFAULT_SIZES`.
- Only the supported pixel sizes above are valid. Render each unique size once
  and reuse the bytes across slots.

### Bundle

- `icopack icon.svg dir/` writes `<stem>.ico`, `<stem>.icns`, and flat
  `<stem>-<size>.png` files.
- Render and optimize each unique size once, then reuse the bytes everywhere.
- Create parent directories. Overwrite existing files without prompting.

## Architecture rules

- `icopack-core` must not depend on `clap` or `egui`. It exposes data and
  `anyhow` errors.
- Keep dependency features minimal: `clap` color is off; `resvg` enables
  text/system fonts plus embedded raster images and SVGZ; `oxipng` enables only
  Zopfli. No `tempfile` runtime dep and
  no `image` framework. The runtime pipeline is memory-only until the final
  write; tests use a small local `TempDir` helper.
- `icopack-cli` owns clap parsing and user-facing output. Put format/size
  decisions in core where the GUI can reuse them. `cli::ConvertOptions` exposes
  `optimize()`, `ico_sizes()`, `icns_sizes()`, and `bundle_icns_sizes()` so the
  GUI does not reimplement the rules.
- GUI-only preferences live in `icopack-gui`:
  - `config.rs` reads/writes `icopack.json` next to the AppImage or macOS
    `.app` bundle, or in the current directory for other builds. Save failures
    are ignored and defaults remain. Source/output paths are not persisted;
    `last_picker_dir` only seeds file/folder dialogs, and `window_position`
    restores the last window position. On X11 the saved position compensates
    for `_NET_FRAME_EXTENTS`; Windows uses the outer position, macOS the inner
    position, and Wayland does not persist position.
  - `i18n.rs` embeds `locales/*.json` with `include_str!`; en-US is the
    fallback. New languages need one JSON file and one `Language` variant.
  - `theme.rs` applies a `ThemeRegistry` entry. Icons are Lucide SVGs tinted
    per call; the SVG URI includes the icon name and color so the texture
    cache invalidates on theme changes. The header offers a theme picker
    (concrete themes only), a tri-state System/Dark/Light button, and the
    language picker instead of a settings window. System mode follows the OS
    within the current theme family; missing light/dark counterparts fall
    back to Fusion.
  - Previews use a fixed 420 px viewport, native pixels, and scale down only
    when the image exceeds the viewport.
  - Text uses `ThemePalette::strong_text` for emphasis and
    `ThemePalette::muted_text` for secondary labels. Never use `.strong()` or
    `.weak()` for panel text.
  - Checkbox labels can put the box on the left (default) or right via
    `CheckboxSide` / `Checkbox::box_side` / `checkbox_with_side`.
- The GUI is a separate crate/binary (`icopack-gui`):
  - no args or `--gui` opens the window;
  - `--gui` plus args prefills the window without running;
  - args without `--gui` delegate to `icopack-cli`;
  - it uses the pinned `egui-kit` git revision and the same `eframe`/`rfd`
    stack as the discforge reference;
  - it calls `run::execute` on a worker, so routing, validation, warnings, and
    progress are shared with the CLI;
  - previews use `Optimize::off`; only Pack runs the selected optimizer;
  - it must not pull egui into the `icopack` CLI binary.
- Progress is a core concern:
  - `icopack-core::progress` owns `Stage`, `ProgressEvent`, `ProgressSink`,
    and `CancelToken`;
  - the CLI renders terminal bars (`--progress auto|always|never`);
  - the GUI forwards the same events through a channel and renders its bottom
    progress bar;
  - cancellation is cooperative and checked between sizes/entries; Zopfli
    runs on a detached worker so the UI stops waiting immediately, but an
    in-flight pass may finish in the background.
- Avoid `unwrap`/`expect` on user input or I/O in library code. Add context to
  errors with the path and operation.
- Prefer small modules with a clear responsibility. Keep public APIs plain
  (sizes, `Vec<u8>`, report structs) so the GUI can use them.

## Testing expectations

Every behavior change needs at least one of:

- a unit test in the relevant core module, or
- a CLI parsing/routing test in `icopack-cli`, or
- a golden-ish integration test using `assets/icon.svg`.

At minimum, keep these covered:

- SVG renders to a square PNG with transparent padding for non-square input.
- PNG encode/decode round-trips RGBA.
- ICO write → read preserves sizes and PNG payloads, including palette PNG entries.
- Extract writes files named by actual pixels.
- Folder pack ignores a misleading filename and uses the decoded size.
- Single-entry `.ico` → `.png` works; multi-entry ICOs require a folder.
- ICNS writer emits the expected chunk types and a correct total length.
- `--zopfli`/`--fast`/`--no-optimize` change the optimizer mode, while Zopfli
  is the default.
- `--win-profile` and `--mac-profile` expand to the documented sets and are
  rejected for the wrong output format.
- GUI config loading/saving, theme selection (including OS default), language
  switching, and profile combobox mapping.
- Theme registry: Fusion dark/light are fixed; other built-ins and custom
  entries can be added/removed; `ThemeChoice::System` resolves from
  `SystemTheme`.
- Combobox popups default to the trigger width unless `popup_width` is set.
- CLI help still contains the platform guide and the size profiles.
- `--progress always` emits stage updates; `--progress never` keeps stderr
  clean.
- GUI prefill/format/optimizer/profile mapping and custom-size parsing.
- GUI progress/cancel uses the same core stages as the CLI.
- GUI config round-trips options/theme/language and missing/invalid config
  falls back to defaults.
- Every locale catalog has the same key set as en-US.
- Native/fit preview sizing never upscales.

Run `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`,
and `cargo test --workspace` before declaring work done.

## Docs and help stay in sync

A change to a flag, default, output name, or format rule must update all of:

1. `clap` help/after-help in `crates/icopack-cli/src/cli.rs`
2. `README.md`
3. this file, if it is a design invariant

Do not document a feature before it exists. Do not leave a shipped flag
undocumented.

## Suggested commit style

Imperative subject, no trailing punctuation, about 50–72 characters:

```text
add ICO folder round-trip with pixel-derived sizes
```

## Definition of done

- `cargo run -p icopack-cli -- assets/icon.svg <tmp>/icon.ico` produces a
  valid multi-size ICO with Zopfli-optimized PNG entries.
- `.icns` and `.png` outputs open correctly on their target platforms (or with
  a format parser in tests).
- ICO → folder → ICO round-trips, including a deliberately swapped image with
  the wrong filename.
- `--help` prints the platform guide.
- `icopack-gui --help` delegates to the CLI without opening a window.
- `icopack-gui --gui` opens the window (manual check on a desktop).
- Tests, clippy, and fmt pass.
- README/AGENTS match the behavior.
