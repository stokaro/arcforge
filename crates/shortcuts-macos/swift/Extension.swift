// The App Intents extension. macOS starts it when Shortcuts runs one of
// ArcForge's actions; it shows no window.

import AppIntents
import ExtensionFoundation
import Foundation

@main
struct ArcForgeShortcutsExtension: AppIntentsExtension {
    init() {
        // Reading the variant keeps its marker in the linked executable.
        log.debug("\(String(cString: arcforge_shortcuts_variant()), privacy: .public)")
    }
}
