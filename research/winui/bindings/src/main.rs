//! Write the bindings of the few WinUI types that ArcForge uses.
//!
//! winui-bindings METADATA_FOLDER FILTER OUTPUT
//!
//! The folder holds the `.winmd` files of the Windows App SDK.
//! `../fetch.ps1` gets them.

fn main() {
    let mut arguments = std::env::args().skip(1);
    let mut next = || arguments.next().expect("METADATA_FOLDER FILTER OUTPUT");
    let changed = windows_bindgen::builder()
        .input(next())
        .input_default()
        .filter_file(next())
        .output(next())
        .implements([
            "Microsoft.UI.Xaml.IApplicationOverrides",
            "Microsoft.UI.Xaml.Markup.IXamlMetadataProvider",
        ])
        .compose("Microsoft.UI.Xaml.Application")
        .dead_code()
        .write();
    println!("{}", if changed { "changed" } else { "unchanged" });
}
