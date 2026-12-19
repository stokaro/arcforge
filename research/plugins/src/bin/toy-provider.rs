//! The toy format as a portable provider: one program for each system,
//! started by the host with no arguments.

use arcforge_plugins_research::toy::ToyProvider;
use arcforge_plugins_research::worker::serve;

fn main() {
    let served = serve(
        &mut ToyProvider::default(),
        std::io::stdin(),
        std::io::stdout(),
        || std::process::exit(0),
    );
    if let Err(error) = served {
        eprintln!("toy-provider: {error}");
        std::process::exit(1);
    }
}
