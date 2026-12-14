//! Where the core puts the private copy of a stream it reads only from a
//! file, such as 7z, RAR or TAR.
//!
//! Explorer's preview host runs at low integrity and can write only below
//! `LocalAppData\Low`, not to the user's temporary folder. Before the first
//! load, the process's private folders move to
//! `<LocalAppDataLow>\ArcForge\preview-sessions`, and one background pass
//! removes what a preview host that crashed left there.

use std::sync::Once;

use arcforge_core::archive::temporary;
use windows_api::Win32::UI::Shell::FOLDERID_LocalAppDataLow;

use super::shell::known_folder_path;

static PREPARED: Once = Once::new();

/// Choose the process's root for private folders, once, before the first
/// load. Blocking for one folder creation: call it on a worker.
pub(super) fn prepare() {
    PREPARED.call_once(|| {
        if let Some(low) = known_folder_path(&FOLDERID_LocalAppDataLow) {
            let base = low.join("ArcForge");
            // The core creates the root itself but needs its parent.
            if std::fs::create_dir_all(&base).is_ok() {
                temporary::use_process_root(base.join("preview-sessions"));
            }
        }
        // A scan of at most a few seconds; a load does not wait for it.
        let _ = std::thread::Builder::new()
            .name("ArcForge preview cleanup".into())
            .spawn(|| {
                let _ = std::panic::catch_unwind(|| {
                    if let Ok(session) = temporary::process_session() {
                        session.clear_abandoned_work();
                    }
                });
            });
    });
}
