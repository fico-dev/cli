//! The banner: the FICO® logo, which a bare `fico` and `decision init`
//! print first.

use std::io::{self, IsTerminal};

use clap::builder::styling::{Ansi256Color, RgbColor};

use super::print;
use super::style::styled;

/// The FICO® logo of the banner: the approved wordmark of FICO's press kit
/// (`fico-logo-coreblue-large.png`), downsampled to 4 rows of half blocks,
/// with each letter downsampled on its own so that the narrow gaps between
/// them survive. The ® is the text symbol, which FICO's brand guide says
/// to always include, at the wordmark's bottom right as in the artwork.
const LOGO: [&str; 4] = [
    "██████ ██  ▄████  ▄████▄ ",
    "██▄▄▄  ██ ██     ██    ██",
    "██▀▀▀  ██ ██     ██    ██",
    "██     ██  ▀████  ▀████▀®",
];

/// The colors of the logo's rows: FICO's Blue 70, `#0A6DE6`, blended in
/// OKLab into FICO's Teal 70, `#58E6E9`, a cyan.
const GRADIENT: [RgbColor; 4] = [
    RgbColor(0x0A, 0x6D, 0xE6),
    RgbColor(0x1B, 0x98, 0xEA),
    RgbColor(0x39, 0xBF, 0xEB),
    RgbColor(0x58, 0xE6, 0xE9),
];

/// The closest colors to [`GRADIENT`] in the 256-color palette, for
/// terminals without 24-bit colors.
const GRADIENT_256: [u8; 4] = [26, 32, 74, 80];

/// Prints the banner on stderr when it is a terminal: the FICO® logo, in a
/// gradient from FICO's blue to cyan when stderr gets colors,
/// with 24-bit colors when `COLORTERM` says that the terminal has them,
/// else with the closest of the 256-color palette. A pipe or a file
/// doesn't get it.
pub(crate) fn banner() {
    if !io::stderr().is_terminal() {
        return;
    }
    let truecolor = std::env::var("COLORTERM")
        .is_ok_and(|value| matches!(value.as_str(), "truecolor" | "24bit"));
    print("");
    for (row, line) in LOGO.iter().enumerate() {
        let style = match truecolor {
            true => GRADIENT[row].on_default(),
            false => Ansi256Color(GRADIENT_256[row]).on_default(),
        };
        print(&format!("  {}", styled(style.bold(), line)));
    }
    print("");
}
