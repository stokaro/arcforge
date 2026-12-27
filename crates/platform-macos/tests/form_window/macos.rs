use std::panic::{AssertUnwindSafe, catch_unwind};

use objc2::rc::autoreleasepool;
use objc2::{MainThreadMarker, msg_send};
use objc2_app_kit::NSApplication;

mod alerts;
mod assistant;
mod drive;
mod forms;
mod menus;
mod pages;
mod pictures;
mod popups;
mod quick_look;
mod tables;

pub(crate) type Test = (&'static str, fn(MainThreadMarker));

pub(crate) fn main() {
    let mtm = MainThreadMarker::new().expect("main runs on the main thread");
    let app = NSApplication::sharedApplication(mtm);
    // NSApplicationActivationPolicyProhibited: no Dock icon, no windows on
    // screen and no activation. A program outside a bundle starts with it,
    // and the setter then answers NO.
    // SAFETY: Both methods have these NSInteger and BOOL signatures.
    let policy: isize = unsafe {
        let _: bool = msg_send![&*app, setActivationPolicy: 2isize];
        msg_send![&*app, activationPolicy]
    };
    assert_eq!(policy, 2, "AppKit must keep this process off the screen");

    let filter = std::env::args().skip(1).find(|word| !word.starts_with('-'));
    let mut failed = 0;
    let mut passed = 0;
    for (name, test) in pages::TESTS
        .iter()
        .chain(tables::TESTS)
        .chain(menus::TESTS)
        .chain(alerts::TESTS)
        .chain(popups::TESTS)
        .chain(quick_look::TESTS)
        .chain(assistant::TESTS)
    {
        if filter.as_ref().is_some_and(|filter| !name.contains(filter)) {
            continue;
        }
        let result = autoreleasepool(|_| catch_unwind(AssertUnwindSafe(|| test(mtm))));
        println!(
            "test {name} ... {}",
            if result.is_ok() { "ok" } else { "FAILED" }
        );
        if result.is_ok() {
            passed += 1;
        } else {
            failed += 1;
        }
    }
    println!("\nform_window: {passed} passed; {failed} failed");
    if let Some(directory) = std::env::var_os("ARCFORGE_FORM_PICTURES") {
        pictures::write(mtm, std::path::Path::new(&directory));
    }
    if failed > 0 {
        std::process::exit(101);
    }
}
