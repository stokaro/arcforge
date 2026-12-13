// A test-only Quick Look preview extension that competes with ArcForge's
// for ZIP and 7z, for scripts/check_macos_quicklook_lifecycle.py. It shows
// one line of text and logs each preview it is asked for, so the check can
// tell from the unified log which extension Quick Look chose. It reads
// nothing from the file.
//
// The check builds it into the executable of a sandboxed .appex inside a
// throwaway app, signs both ad hoc, registers them on a disposable Mac and
// removes them at the end:
//
//   xcrun swiftc -application-extension -target arm64-apple-macos11 \
//     scripts/macos_quicklook_competitor.swift -o competitor-preview

import AppKit
import Foundation
import QuickLookUI
import os

/// The text each log line starts with.
let prefix = "ArcForge lifecycle competitor:"
let log = Logger(subsystem: "test.arcforge.quicklook-competitor", category: "preview")

@objc(ArcForgeLifecycleCompetitorController)
final class CompetitorController: NSViewController, QLPreviewingController {
    override func loadView() {
        let label = NSTextField(labelWithString: "Test competitor preview")
        label.translatesAutoresizingMaskIntoConstraints = false
        let root = NSView(frame: NSRect(x: 0, y: 0, width: 480, height: 240))
        root.addSubview(label)
        NSLayoutConstraint.activate([
            label.centerXAnchor.constraint(equalTo: root.centerXAnchor),
            label.centerYAnchor.constraint(equalTo: root.centerYAnchor),
        ])
        view = root
    }

    func preparePreviewOfFile(at url: URL, completionHandler handler: @escaping (Error?) -> Void) {
        if url.lastPathComponent == "Declined.zip" {
            log.notice("\(prefix, privacy: .public) declining .zip")
            handler(CocoaError(.featureUnsupported))
            return
        }
        // The suffix only: a file name is the user's.
        log.notice("\(prefix, privacy: .public) showing .\(url.pathExtension, privacy: .public)")
        handler(nil)
    }
}

@_silgen_name("NSExtensionMain")
func extensionMain(_ argc: Int32, _ argv: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>) -> Int32

// Keeps the principal class linked, then hands over to Foundation.
_ = CompetitorController.self
exit(extensionMain(CommandLine.argc, CommandLine.unsafeArgv))
