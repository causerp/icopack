# icopack

Turn one SVG into a Windows `.ico`, a macOS `.icns`, and optimized PNGs for
Linux and the web. It also extracts `.ico` files into PNG folders, packs PNG
folders back into `.ico`, and supports Windows/macOS size profiles.

- **CLI** — `icopack` for scripts, CI, and headless use.
- **GUI** — `icopack-gui`, a desktop app. The GUI already includes the CLI
  logic, so you do **not** need the CLI package to use it. Linux GUI builds
  use glibc because the window backend loads X11 at runtime.

## Download

| Platform | CLI | GUI | AppImage |
| --- | --- | --- | --- |
| Linux x86_64 | `icopack-cli-<tag>-x86_64-unknown-linux-musl.tar.gz` | `icopack-gui-<tag>-x86_64-unknown-linux-gnu.tar.gz` | `icopack-gui-<tag>-x86_64-unknown-linux-gnu.AppImage.zip` |
| Linux ARM64 | `icopack-cli-<tag>-aarch64-unknown-linux-musl.tar.gz` | `icopack-gui-<tag>-aarch64-unknown-linux-gnu.tar.gz` | `icopack-gui-<tag>-aarch64-unknown-linux-gnu.AppImage.zip` |
| Windows x86_64 | `icopack-cli-<tag>-x86_64-pc-windows-gnu.zip` | `icopack-gui-<tag>-x86_64-pc-windows-gnu.zip` | — |
| Windows ARM64 | `icopack-cli-<tag>-aarch64-pc-windows-gnullvm.zip` | `icopack-gui-<tag>-aarch64-pc-windows-gnullvm.zip` | — |
| macOS ARM64 | `icopack-cli-<tag>-aarch64-apple-darwin.tar.gz` | `icopack-gui-<tag>-aarch64-apple-darwin.zip` | — |

## Notes

- The AppImage is Type 2 and needs FUSE 2, or run it with
  `--appimage-extract-and-run`. It is shipped as a zip with the README and
  license; extract before running.
- The macOS GUI is an unsigned `.app` bundle; the CLI is a separate archive.

---
