// Copyright 2026 The AccessKit Authors. All rights reserved.
// Licensed under the Apache License, Version 2.0 (found in
// the LICENSE-APACHE file) or the MIT license (found in
// the LICENSE-MIT file), at your option.

mod focus;
mod harness;
mod options;
mod outline_rows;
mod panes;
mod splitters;
mod subclassing_adapter;
mod tooltips;
mod util;

fn main() -> std::process::ExitCode {
    harness::run(&[
        ("focus", focus::TESTS),
        ("options", options::TESTS),
        ("outline_rows", outline_rows::TESTS),
        ("panes", panes::TESTS),
        ("splitters", splitters::TESTS),
        ("subclassing_adapter", subclassing_adapter::TESTS),
        ("tooltips", tooltips::TESTS),
    ])
}
