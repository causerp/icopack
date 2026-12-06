//! End-to-end CLI tests. These use the real binary and the project icon.

#![allow(clippy::needless_return)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn icopack() -> Command {
    return Command::new(env!("CARGO_BIN_EXE_icopack"));
}

fn run(args: &[&str]) -> Output {
    let output = icopack()
        .args(args)
        .output()
        .expect("failed to launch icopack");
    assert!(
        output.status.success(),
        "icopack {args:?} failed\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    return output;
}

fn project_icon() -> PathBuf {
    return Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/icon.svg");
}

const TINY_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"><rect width="8" height="8" fill="#eab308"/></svg>"##;

#[test]
fn svg_to_ico_extract_and_pack_roundtrips() {
    let directory = common::TempDir::new();
    let ico = directory.path().join("icon.ico");
    let pngs = directory.path().join("pngs");
    let repacked = directory.path().join("repacked.ico");

    run(&[
        project_icon().to_str().unwrap(),
        ico.to_str().unwrap(),
        "--fast",
    ]);
    let original = icopack_core::ico::read(&ico).unwrap();
    assert_eq!(
        original.iter().map(|image| image.width).collect::<Vec<_>>(),
        icopack_core::ICO_DEFAULT_SIZES
    );

    run(&[ico.to_str().unwrap(), pngs.to_str().unwrap(), "--fast"]);
    let extracted = fs::read_dir(&pngs)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect::<Vec<_>>();
    assert_eq!(extracted.len(), icopack_core::ICO_DEFAULT_SIZES.len());
    for path in &extracted {
        let name = path.file_name().unwrap().to_string_lossy();
        assert!(name.starts_with("icon-"), "{name}");
        assert!(name.ends_with(".png"), "{name}");
    }

    run(&[pngs.to_str().unwrap(), repacked.to_str().unwrap(), "--fast"]);
    let roundtripped = icopack_core::ico::read(&repacked).unwrap();
    assert_eq!(
        roundtripped
            .iter()
            .map(|image| (image.width, image.height))
            .collect::<Vec<_>>(),
        original
            .iter()
            .map(|image| (image.width, image.height))
            .collect::<Vec<_>>()
    );
}

#[test]
fn default_path_is_zopfli() {
    let directory = common::TempDir::new();
    let svg = directory.path().join("tiny.svg");
    fs::write(&svg, TINY_SVG).unwrap();
    let output = run(&[
        svg.to_str().unwrap(),
        "--sizes",
        "16",
        directory.path().join("tiny.ico").to_str().unwrap(),
    ]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("zopfli"), "{stdout}");
}

#[test]
fn default_output_is_the_input_stem_with_ico() {
    let directory = common::TempDir::new();
    let svg = directory.path().join("tiny.svg");
    fs::write(&svg, TINY_SVG).unwrap();
    run(&[svg.to_str().unwrap(), "--sizes", "16"]);
    assert!(directory.path().join("tiny.ico").exists());
}

#[test]
fn single_entry_ico_converts_to_png_but_multi_entry_requires_a_folder() {
    let directory = common::TempDir::new();
    let svg = directory.path().join("tiny.svg");
    fs::write(&svg, TINY_SVG).unwrap();
    let single_ico = directory.path().join("single.ico");
    run(&[
        svg.to_str().unwrap(),
        single_ico.to_str().unwrap(),
        "--sizes",
        "16",
        "--fast",
    ]);
    let png = directory.path().join("single.png");
    run(&[
        single_ico.to_str().unwrap(),
        png.to_str().unwrap(),
        "--fast",
    ]);
    assert!(fs::read(&png).unwrap().starts_with(b"\x89PNG\r\n\x1a\n"));

    let multi_ico = directory.path().join("multi.ico");
    run(&[
        project_icon().to_str().unwrap(),
        multi_ico.to_str().unwrap(),
        "--fast",
    ]);
    let output = icopack()
        .args([
            multi_ico.to_str().unwrap(),
            directory.path().join("multi.png").to_str().unwrap(),
            "--fast",
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("extract to a folder"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn progress_always_emits_stage_updates_and_never_is_silent() {
    let directory = common::TempDir::new();
    let svg = directory.path().join("tiny.svg");
    fs::write(&svg, TINY_SVG).unwrap();

    let output = icopack()
        .args([
            svg.to_str().unwrap(),
            directory.path().join("progress.ico").to_str().unwrap(),
            "--sizes",
            "16",
            "--fast",
            "--progress",
            "always",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Rendering") || stderr.contains("Optimizing"),
        "{stderr}"
    );
    assert!(stderr.contains("Writing"), "{stderr}");

    let output = icopack()
        .args([
            svg.to_str().unwrap(),
            directory.path().join("quiet.ico").to_str().unwrap(),
            "--sizes",
            "16",
            "--fast",
            "--progress",
            "never",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(
        output.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn help_contains_the_platform_guide() {
    let output = run(&["--help"]);
    let help = String::from_utf8_lossy(&output.stdout);
    assert!(help.contains("PLATFORM GUIDE"), "{help}");
    assert!(help.contains("Contents/Resources/icon.icns"), "{help}");
    assert!(help.contains("hicolor"), "{help}");
    assert!(help.contains("CFBundleIconFile"), "{help}");
}
