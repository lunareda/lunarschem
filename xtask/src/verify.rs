// SPDX-License-Identifier: GPL-3.0-or-later
//! `cargo xtask verify`: every check in one run, with how long each took.

use std::process::{Command, ExitCode};
use std::time::Instant;

const CODE: &[&[&str]] = &[
    &["cargo", "fmt", "--check"],
    &[
        "cargo",
        "clippy",
        "--workspace",
        "--all-targets",
        "--",
        "-D",
        "warnings",
    ],
    &["cargo", "test", "--workspace", "--no-fail-fast"],
    &["cargo", "xtask", "layers"],
    &["cargo", "xtask", "brand-check"],
    &["cargo", "xtask", "ui-components"],
    &[
        "cargo",
        "check",
        "--target",
        "wasm32-unknown-unknown",
        "-p",
        "ferroschem-web",
    ],
];
/// What runs ferroschem-cli on the PDKs. `--quick` leaves these out.
const PDKS: &[&[&str]] = &[
    &["cargo", "build", "--release", "-p", "ferroschem-cli"],
    &["python3", "scripts/pdk-checks/parity.py"],
    &[
        "python3",
        "scripts/pdk-checks/pdk_checks.py",
        "--suite",
        "full",
        "--work",
        "target/pdk-checks/work",
        "--out",
        "target/pdk-checks/results",
    ],
];

pub fn run_verify(args: &[String]) -> ExitCode {
    let quick = args.iter().any(|a| a == "--quick");
    let steps = CODE.iter().chain(PDKS.iter().filter(|_| !quick));
    let mut report = Vec::new();
    let start = Instant::now();
    for step in steps {
        let Some((program, rest)) = step.split_first() else {
            continue;
        };
        let line = step.join(" ");
        println!("\n== {line}");
        let began = Instant::now();
        let ok = Command::new(program)
            .args(rest)
            .env("FERROSCHEM_CLI", "target/release/ferroschem-cli")
            .status()
            .is_ok_and(|status| status.success());
        report.push((line, ok, began.elapsed().as_secs()));
    }
    println!();
    for (line, ok, seconds) in &report {
        println!(
            "{} {seconds:5} s  {line}",
            if *ok { "ok  " } else { "FAIL" }
        );
    }
    println!("{} s in all", start.elapsed().as_secs());
    if report.iter().all(|(_, ok, _)| *ok) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
