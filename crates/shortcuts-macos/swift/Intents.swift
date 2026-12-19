// The three actions ArcForge adds to Shortcuts, their choices and their
// results. Shortcuts reads them from the metadata that Apple's
// appintentsmetadataprocessor writes at build time, so every title,
// description and choice here is a constant.

import AppIntents
import Foundation
import UniformTypeIdentifiers

// The choices are strings and booleans, not AppEnum types: on macOS 26.6
// Shortcuts showed an AppEnum parameter's cases in the editor, but a run
// passed the extension no value for it (docs/decisions/shortcuts.md).

/// The formats Create Archive offers: those this edition writes, from the
/// library. The value is the word presets and the command line use.
struct FormatOptions: DynamicOptionsProvider {
    struct Choice: Decodable {
        let value: String
        let title: String
    }

    func results() async throws -> IntentItemCollection<String> {
        let text = arcforge_shortcuts_formats()
        defer { arcforge_shortcuts_string_free(text) }
        let json = text.map { String(cString: $0) } ?? "[]"
        let choices = (try? JSONDecoder().decode([Choice].self, from: Data(json.utf8))) ?? []
        return IntentItemCollection(sections: [
            IntentItemSection(items: choices.map { IntentItem($0.value, title: "\($0.title)") }),
        ])
    }
}

/// What a test found, as the result's Status shows it.
enum TestStatus {
    static func title(_ outcome: String) -> String {
        switch outcome {
        case "verified": "Intact"
        case "damaged": "Damaged"
        case "incomplete": "Incomplete"
        default: "Not Checked"
        }
    }
}

/// The result of Test Archive. Shortcuts offers each property as a value
/// of the result, such as for an If action.
struct ArchiveTestResult: TransientAppEntity {
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Archive Test Result"

    /// Intact, Damaged, Not Checked (nothing is damaged, but some items
    /// have no checksum) or Incomplete (a limit stopped the test).
    @Property(title: "Status")
    var status: String

    @Property(title: "Message")
    var message: String

    @Property(title: "Damaged Items")
    var damagedItems: [String]

    @Property(title: "Checked Items")
    var checkedCount: Int

    @Property(title: "Damaged Item Count")
    var damagedCount: Int

    init() {
        status = ""
        message = ""
        damagedItems = []
        checkedCount = 0
        damagedCount = 0
    }

    var displayRepresentation: DisplayRepresentation {
        DisplayRepresentation(title: "\(message)")
    }
}

/// The new archive and any other volumes, from files and folders.
struct CreateArchiveIntent: AppIntent, ProgressReportingIntent {
    static let title: LocalizedStringResource = "Create Archive"
    static let description = IntentDescription(
        "Puts files and folders into a new archive in the folder you choose. The files themselves stay as they are. An existing archive is never replaced.",
        categoryName: "Archives",
        searchKeywords: ["compress", "zip", "archive"],
        resultValueName: "Archive"
    )
    static let openAppWhenRun = false

    @Parameter(
        title: "Files",
        description: "The files and folders to put into the archive.",
        supportedContentTypes: [.item, .folder],
        inputConnectionBehavior: .connectToPreviousIntentResult
    )
    var files: [IntentFile]

    @Parameter(
        title: "Folder",
        description: "The folder the archive goes into.",
        supportedContentTypes: [.folder]
    )
    var folder: IntentFile

    // Shortcuts on macOS 26.6 never runs a shortcut's first Create Archive
    // whose Format has no value and no static default: it asks for no access
    // and starts no extension. An empty default avoids that and means the
    // same as no format. Swift offers a default beside an options provider
    // only from macOS 26 on, so `cargo xtask package` compiles this file a
    // second time, for macOS 26 and with ARCFORGE_SHORTCUTS_METADATA, for the
    // metadata alone. The extension is built from the other declaration and
    // runs on macOS 15 (docs/decisions/shortcuts.md).
    #if ARCFORGE_SHORTCUTS_METADATA
    @Parameter(
        title: "Format",
        description: "Leave it empty for the preset's format, or ZIP.",
        default: "",
        optionsProvider: FormatOptions()
    )
    var format: String?
    #else
    @Parameter(
        title: "Format",
        description: "Leave it empty for the preset's format, or ZIP.",
        optionsProvider: FormatOptions()
    )
    var format: String?
    #endif

    @Parameter(
        title: "Level",
        description: "How hard to compress, as the format counts it. Leave it empty for the usual level.",
        inclusiveRange: (0, 22)
    )
    var level: Int?

    @Parameter(
        title: "Archive Name",
        description: "The file name of the new archive. Leave it empty for a name from the files."
    )
    var name: String?

    @Parameter(
        title: "Preset",
        description: "The name of an ArcForge preset for new archives. Format and Level here override it."
    )
    var preset: String?

    @Parameter(
        title: "Keep Both",
        description: "If an item of that name exists, add a number to the new name. When off, the action stops and writes nothing.",
        default: false
    )
    var keepBoth: Bool

    static var parameterSummary: some ParameterSummary {
        Summary("Create \(\.$format) archive from \(\.$files) in \(\.$folder)") {
            \.$name
            \.$level
            \.$preset
            \.$keepBoth
        }
    }

    func perform() async throws -> some IntentResult & ReturnsValue<[IntentFile]> {
        var request: [String: Any] = [
            "operation": "create",
            "inputs": try paths(files),
            "folder": try path(folder),
            "if_exists": keepBoth ? "keep_both" : "stop",
        ]
        request["name"] = name
        request["format"] = format
        request["level"] = level
        request["preset"] = preset
        request["settings"] = Runner.settingsPath
        let outcome = try await Runner.run(request, files: files + [folder], progress: progress)
        return .result(value: try outcome.completedFiles())
    }
}

/// Everything in an archive, into a new folder.
struct ExtractArchiveIntent: AppIntent, ProgressReportingIntent {
    static let title: LocalizedStringResource = "Extract Archive"
    static let description = IntentDescription(
        "Extracts everything in an archive into a new folder in the folder you choose. A canceled or failed extraction leaves nothing behind.",
        categoryName: "Archives",
        searchKeywords: ["unzip", "decompress", "unpack", "expand"],
        resultValueName: "Extracted Folder"
    )
    static let openAppWhenRun = false

    @Parameter(
        title: "Archive",
        description: "The archive to extract.",
        supportedContentTypes: [.data],
        inputConnectionBehavior: .connectToPreviousIntentResult
    )
    var archive: IntentFile

    @Parameter(
        title: "Folder",
        description: "The folder the new folder goes into.",
        supportedContentTypes: [.folder]
    )
    var folder: IntentFile

    @Parameter(
        title: "Folder Name",
        description: "The name of the new folder. Leave it empty for the archive's name."
    )
    var name: String?

    @Parameter(
        title: "Preset",
        description: "The name of an ArcForge preset for extracting."
    )
    var preset: String?

    @Parameter(
        title: "Keep Both",
        description: "If an item of that name exists, add a number to the new name. When off, the action stops and writes nothing.",
        default: false
    )
    var keepBoth: Bool

    @Parameter(
        title: "Keep Partial Result",
        description: "When some items cannot be extracted, keep the others. The shortcut still stops and names what is missing.",
        default: false
    )
    var keepPartial: Bool

    static var parameterSummary: some ParameterSummary {
        Summary("Extract \(\.$archive) into \(\.$folder)") {
            \.$name
            \.$keepBoth
            \.$keepPartial
            \.$preset
        }
    }

    func perform() async throws -> some IntentResult & ReturnsValue<[IntentFile]> {
        var request: [String: Any] = [
            "operation": "extract",
            "archive": try path(archive),
            "folder": try path(folder),
            "if_exists": keepBoth ? "keep_both" : "stop",
            "keep_partial": keepPartial,
        ]
        request["name"] = name
        request["preset"] = preset
        request["settings"] = Runner.settingsPath
        let outcome = try await Runner.run(request, files: [archive, folder], progress: progress)
        return .result(value: try outcome.completedFiles())
    }
}

/// Read every item of an archive and compare it with its checksum.
struct TestArchiveIntent: AppIntent, ProgressReportingIntent {
    static let title: LocalizedStringResource = "Test Archive"
    static let description = IntentDescription(
        "Reads every item in an archive and compares it with its checksum. Nothing is written.",
        categoryName: "Archives",
        searchKeywords: ["verify", "check", "integrity"],
        resultValueName: "Test Result"
    )
    static let openAppWhenRun = false

    @Parameter(
        title: "Archive",
        description: "The archive to test.",
        supportedContentTypes: [.data],
        inputConnectionBehavior: .connectToPreviousIntentResult
    )
    var archive: IntentFile

    @Parameter(
        title: "Stop If Damaged",
        description: "Stop the shortcut with an error when an item is damaged. Turn it off to check the result's Status instead.",
        default: true
    )
    var stopIfDamaged: Bool

    static var parameterSummary: some ParameterSummary {
        Summary("Test \(\.$archive)") {
            \.$stopIfDamaged
        }
    }

    func perform() async throws -> some IntentResult & ReturnsValue<ArchiveTestResult> {
        let request: [String: Any] = [
            "operation": "test",
            "archive": try path(archive),
        ]
        let outcome = try await Runner.run(request, files: [archive], progress: progress)
        guard outcome.status == "completed", let test = outcome.test else {
            throw ArchiveActionError(outcome.message)
        }
        if test.outcome == "damaged" && stopIfDamaged {
            throw ArchiveActionError(outcome.message)
        }
        let result = ArchiveTestResult()
        result.status = TestStatus.title(test.outcome)
        result.message = outcome.message
        result.damagedItems = test.problems
        result.checkedCount = Int(test.verified)
        result.damagedCount = Int(test.damaged)
        return .result(value: result)
    }
}
