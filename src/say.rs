// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Where the program's lines go. A command's own output (a listing, a report, `serve`'s port line) goes to standard output
//! with `println!`, allowed where it is written; every progress, log and warning line goes to standard error with
//! [`progress!`](crate::progress), so a script reading a command's output gets nothing else. Clippy refuses the print macros
//! everywhere else (clippy.toml).

use std::fmt;
use std::io::Write;

/// Writes one line to standard error, as `eprintln!` does, without panicking when it can't.
#[macro_export]
macro_rules! progress {
    () => {
        $crate::say::line(format_args!(""))
    };
    ($($arg:tt)*) => {
        $crate::say::line(format_args!($($arg)*))
    };
}

/// Writes to standard error without ending the line (a download's count, rewritten with `\r`).
#[macro_export]
macro_rules! progress_part {
    ($($arg:tt)*) => {
        $crate::say::part(format_args!($($arg)*))
    };
}

#[doc(hidden)]
pub fn line(args: fmt::Arguments<'_>) {
    let mut err = std::io::stderr().lock();
    let _ = err.write_fmt(args);
    let _ = err.write_all(b"\n");
}

#[doc(hidden)]
pub fn part(args: fmt::Arguments<'_>) {
    let mut err = std::io::stderr().lock();
    let _ = err.write_fmt(args);
    let _ = err.flush();
}
