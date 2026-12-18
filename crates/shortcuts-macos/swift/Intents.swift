// The three actions ArcForge adds to Shortcuts, their choices and their
// results. Shortcuts reads them from the metadata that Apple's
// appintentsmetadataprocessor writes at build time, so every title,
// description and choice here is a constant.

import AppIntents
import Foundation
import UniformTypeIdentifiers

/// The format of a new archive. The raw values are the names presets and
/// the command line use (`PresetFormat::name` in the core).
enum ArchiveFormat: String, AppEnum {
    case zip = "zip"
    case sevenZip = "7z"
    case rar = "rar"
    case tar = "tar"
    case tarGzip = "tar.gz"
    case tarBzip2 = "tar.bz2"
    case tarXz = "tar.xz"
    case tarZstandard = "tar.zst"

    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Archive Format"
    static let caseDisplayRepresentations: [ArchiveFormat: DisplayRepresentation] = [
        .zip: "ZIP",
        .sevenZip: "7z",
        .rar: "RAR",
        .tar: "TAR",
        .tarGzip: "TAR, gzip",
        .tarBzip2: "TAR, bzip2",
        .tarXz: "TAR, XZ",
        .tarZstandard: "TAR, Zstandard",
    ]
}

/// What an action does when the archive or folder it would make exists.
enum ExistingItemChoice: String, AppEnum {
    case stop = "stop"
    case keepBoth = "keep_both"

    static let typeDisplayRepresentation: TypeDisplayRepresentation = "If It Exists"
    static let caseDisplayRepresentations: [ExistingItemChoice: DisplayRepresentation] = [
        .stop: DisplayRepresentation(title: "Stop", subtitle: "Write nothing and stop the shortcut"),
        .keepBoth: DisplayRepresentation(title: "Keep Both", subtitle: "Add a number to the new name"),
    ]
}

/// What a test found.
enum ArchiveTestStatus: String, AppEnum {
    case verified = "verified"
    case damaged = "damaged"
    case unverified = "unverified"
    case incomplete = "incomplete"

    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Test Status"
    static let caseDisplayRepresentations: [ArchiveTestStatus: DisplayRepresentation] = [
        .verified: DisplayRepresentation(title: "Intact", subtitle: "Every item matched its checksum"),
        .damaged: DisplayRepresentation(title: "Damaged", subtitle: "Some items failed the check"),
        .unverified: DisplayRepresentation(title: "Not Checked", subtitle: "Nothing is damaged; some items have no checksum"),
        .incomplete: DisplayRepresentation(title: "Incomplete", subtitle: "A limit stopped the test"),
    ]
}

/// The result of Test Archive. Shortcuts offers each property as a value
/// of the result, such as for an If action.
struct ArchiveTestResult: TransientAppEntity {
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Archive Test Result"

    @Property(title: "Status")
    var status: ArchiveTestStatus

    @Property(title: "Message")
    var message: String

    @Property(title: "Damaged Items")
    var damagedItems: [String]

    @Property(title: "Checked Items")
    var checkedCount: Int

    @Property(title: "Damaged Item Count")
    var damagedCount: Int

    init() {
        status = .verified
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

    @Parameter(
        title: "Format",
        description: "Leave it empty for the preset's format, or ZIP."
    )
    var format: ArchiveFormat?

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

    @Parameter(title: "If It Exists", default: .stop)
    var ifExists: ExistingItemChoice

    static var parameterSummary: some ParameterSummary {
        Summary("Create \(\.$format) archive from \(\.$files) in \(\.$folder)") {
            \.$name
            \.$level
            \.$preset
            \.$ifExists
        }
    }

    func perform() async throws -> some IntentResult & ReturnsValue<[IntentFile]> {
        var request: [String: Any] = [
            "operation": "create",
            "inputs": try paths(files),
            "folder": try path(folder),
            "if_exists": ifExists.rawValue,
        ]
        request["name"] = name
        request["format"] = format?.rawValue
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

    @Parameter(title: "If It Exists", default: .stop)
    var ifExists: ExistingItemChoice

    @Parameter(
        title: "Keep Partial Result",
        description: "When some items cannot be extracted, keep the others. The shortcut still stops and names what is missing.",
        default: false
    )
    var keepPartial: Bool

    static var parameterSummary: some ParameterSummary {
        Summary("Extract \(\.$archive) into \(\.$folder)") {
            \.$name
            \.$ifExists
            \.$keepPartial
            \.$preset
        }
    }

    func perform() async throws -> some IntentResult & ReturnsValue<[IntentFile]> {
        var request: [String: Any] = [
            "operation": "extract",
            "archive": try path(archive),
            "folder": try path(folder),
            "if_exists": ifExists.rawValue,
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
        let status = ArchiveTestStatus(rawValue: test.outcome) ?? .unverified
        if status == .damaged && stopIfDamaged {
            throw ArchiveActionError(outcome.message)
        }
        let result = ArchiveTestResult()
        result.status = status
        result.message = outcome.message
        result.damagedItems = test.problems
        result.checkedCount = Int(test.verified)
        result.damagedCount = Int(test.damaged)
        return .result(value: result)
    }
}
