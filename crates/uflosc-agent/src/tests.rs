// SPDX-License-Identifier: AGPL-3.0-or-later
//! The command line, kept as test data, so that nothing people, units and scripts use goes or changes unnoticed.

use std::{ffi::OsString, fmt::Write as _};

use kernoid_runtime::cli::program;

use super::{Cli, Setup, arguments};

/// What `line` is read as: words separated by spaces, first the environment as `NAME=value`.
fn read(line: &str) -> String {
    let mut words = line.split(' ').filter(|word| !word.is_empty()).peekable();
    let mut environment = Vec::new();
    while let Some((name, value)) = words.peek().and_then(|word| word.split_once('=')) {
        if name.starts_with('-') {
            break;
        }
        environment.push((name, value));
        words.next();
    }
    let given: Vec<OsString> = words.map(OsString::from).collect();
    let look_up = |name: &str| environment.iter().find(|(n, _)| *n == name).map(|(_, value)| value.into());
    match arguments(given, look_up) {
        Ok(read) => format!("{read:?}"),
        Err(stop) => format!("exit {}", stop.code),
    }
}

/// The command line as it is now, for `testdata/`: `UPDATE_TESTDATA=1 cargo test -p uflosc-agent command_line`.
#[test]
fn the_command_line_is_the_kept_one() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/testdata");
    let (outlines, cases) = (format!("{folder}/command-line.txt"), format!("{folder}/command-line-cases.txt"));
    let outline = program::<Cli>("uflosc-agent").outline() + &program::<Setup>("uflosc-agent").outline();
    let kept = std::fs::read_to_string(&cases).unwrap();
    let mut now = String::new();
    for line in kept.lines() {
        match line.split_once('\t').map_or(line, |(arguments, _)| arguments) {
            comment if comment.starts_with('#') => writeln!(now, "{comment}").unwrap(),
            arguments => writeln!(now, "{arguments}\t{}", read(arguments)).unwrap(),
        }
    }
    if std::env::var_os("UPDATE_TESTDATA").is_some() {
        std::fs::write(&outlines, &outline).unwrap();
        std::fs::write(&cases, &now).unwrap();
    }
    assert_eq!(outline, std::fs::read_to_string(&outlines).unwrap());
    for (kept, now) in kept.lines().zip(now.lines()) {
        assert_eq!(kept, now);
    }
}

#[test]
fn it_brings_the_licences_of_what_is_in_it() {
    let all = super::LICENSES;
    let has = |name: &str| all.lines().any(|line| line == name);
    assert!(has("Rust's standard library") && has("tokio") && !has("svelte"));
}
