// Runs one request through the Rust library: on a thread of its own, with
// the files' sandbox access held, the extension kept running, progress
// reported to Shortcuts, and a cancel in Shortcuts noticed.

import AppIntents
import Foundation
import os

let log = Logger(subsystem: "com.stokaro.arcforge.shortcuts", category: "actions")

/// A failure the user reads in Shortcuts: "Create Archive failed: …".
struct ArchiveActionError: Error, CustomLocalizedStringResourceConvertible {
    let message: String

    init(_ message: String) {
        self.message = message
    }

    var localizedStringResource: LocalizedStringResource {
        "\(message)"
    }
}

/// The outcome the library returns, as `Outcome` in src/lib.rs writes it.
struct Outcome: Decodable {
    struct Failure: Decodable {
        let code: String
        let message: String
    }

    struct Test: Decodable {
        let outcome: String
        let verified: UInt64
        let damaged: UInt64
        let unverified: UInt64
        let not_tested: UInt64
        let problems: [String]
    }

    let status: String
    let error: Failure?
    let message: String
    let outputs: [String]
    let missing: [String]
    let missing_count: UInt64
    let test: Test?

    /// The files a completed job made, or the job's failure as an error.
    func completedFiles() throws -> [IntentFile] {
        guard status == "completed" else {
            throw ArchiveActionError(message)
        }
        return outputs.map { IntentFile(fileURL: URL(fileURLWithPath: $0)) }
    }
}

/// The path of a file Shortcuts handed over. Shortcuts gives an action
/// the file itself, with access to it, for a file the user chose or a
/// previous action made.
/// A choice as the log may show it: a short word, or "other" for any other
/// text, which a variable may have filled with a name.
func choice(_ value: Any) -> String {
    let text = "\(value)"
    let word = text.count <= 12 && text.allSatisfy { $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "." || $0 == "_") }
    return word ? text : "other"
}

func path(_ file: IntentFile) throws -> String {
    guard let url = file.fileURL, url.isFileURL else {
        throw ArchiveActionError("“\(file.filename)” is not a file on this Mac. Save it to a folder first.")
    }
    return url.path
}

func paths(_ files: [IntentFile]) throws -> [String] {
    try files.map(path)
}

/// The base priority of the calling thread. RunningBoard lowers it to the
/// background band when Shortcuts stops waiting for the extension.
func basePriority() -> Int32 {
    var info = thread_extended_info_data_t()
    var count = mach_msg_type_number_t(MemoryLayout<thread_extended_info_data_t>.size / MemoryLayout<natural_t>.size)
    let thread = mach_thread_self()
    defer { mach_port_deallocate(mach_task_self_, thread) }
    let status = withUnsafeMutablePointer(to: &info) {
        $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) {
            thread_info(thread, thread_flavor_t(THREAD_EXTENDED_INFO), $0, &count)
        }
    }
    return status == KERN_SUCCESS ? info.pth_priority : -1
}

/// One job's handle, shared by the threads that run and watch it.
final class JobHandle: @unchecked Sendable {
    let pointer: OpaquePointer
    private let lock = NSLock()
    private var finished = false

    init() {
        pointer = arcforge_shortcuts_job_new()
    }

    deinit {
        arcforge_shortcuts_job_free(pointer)
    }

    var isFinished: Bool {
        lock.lock()
        defer { lock.unlock() }
        return finished
    }

    func finish() {
        lock.lock()
        finished = true
        lock.unlock()
    }

    func cancel() {
        log.notice("Shortcuts requested cancellation")
        arcforge_shortcuts_job_cancel(pointer)
    }
}

enum Runner {
    /// The desktop's settings file, for presets. The sandbox gives the
    /// extension its own home folder, so this is the user's real one; the
    /// extension may read that one folder of it.
    static var settingsPath: String? {
        guard let home = getpwuid(getuid())?.pointee.pw_dir else {
            return nil
        }
        return String(cString: home) + "/Library/Application Support/ArcForge/settings.json"
    }

    /// Run `request` to its end. `files` are the ones whose access the
    /// work needs.
    static func run(_ request: [String: Any], files: [IntentFile], progress: Progress) async throws -> Outcome {
        guard JSONSerialization.isValidJSONObject(request),
              let body = try? JSONSerialization.data(withJSONObject: request),
              let text = String(data: body, encoding: .utf8)
        else {
            throw ArchiveActionError("ArcForge could not read the action's values.")
        }
        let operation = request["operation"] as? String ?? "?"
        // The files' access lasts for the job.
        let urls = files.compactMap(\.fileURL)
        let accessed = urls.filter { $0.startAccessingSecurityScopedResource() }
        defer { accessed.forEach { $0.stopAccessingSecurityScopedResource() } }
        // Without an activity the system suspends the extension after
        // about a minute, even while Shortcuts waits for it.
        let activity = ProcessInfo.processInfo.beginActivity(options: [.userInitiated], reason: "ArcForge archive action")
        defer { ProcessInfo.processInfo.endActivity(activity) }

        let job = JobHandle()
        progress.totalUnitCount = 1000
        progress.cancellationHandler = { job.cancel() }
        // The choices, never a name or a path.
        let choices = ["format", "level", "if_exists", "keep_partial"]
            .compactMap { key in request[key].map { "\(key)=\(choice($0))" } }
            .joined(separator: " ")
        let preset = request["preset"] == nil ? "" : " preset"
        log.notice("\(operation, privacy: .public) starts with \(files.count) files \(choices, privacy: .public)\(preset, privacy: .public)")
        let started = DispatchTime.now()
        let watcher = Thread {
            watch(job, progress: progress, started: started)
        }
        watcher.qualityOfService = .userInitiated
        watcher.start()
        let outcome: String = await withTaskCancellationHandler {
            await withCheckedContinuation { continuation in
                let worker = Thread {
                    let result = text.withCString { arcforge_shortcuts_job_run(job.pointer, $0) }
                    let outcome = result.map { String(cString: $0) } ?? ""
                    arcforge_shortcuts_string_free(result)
                    job.finish()
                    continuation.resume(returning: outcome)
                }
                worker.qualityOfService = .userInitiated
                // The core's decoders expect the stack of a Rust thread.
                worker.stackSize = 16 << 20
                worker.start()
            }
        } onCancel: {
            job.cancel()
        }
        guard let decoded = try? JSONDecoder().decode(Outcome.self, from: Data(outcome.utf8)) else {
            throw ArchiveActionError("ArcForge returned a result the action cannot read.")
        }
        log.notice("\(operation, privacy: .public) ends: \(decoded.status, privacy: .public) \(decoded.error?.code ?? "", privacy: .public), \(decoded.outputs.count) outputs, \(decoded.missing_count) missing")
        progress.completedUnitCount = 1000
        return decoded
    }

    /// Four times a second: pass the job's progress to Shortcuts, and the
    /// thread's base priority to the job, which cancels itself when the
    /// priority shows that Shortcuts stopped waiting (src/watch.rs).
    private static func watch(_ job: JobHandle, progress: Progress, started: DispatchTime) {
        var reported = false
        while !job.isFinished {
            let done = arcforge_shortcuts_job_progress(job.pointer)
            if done >= 0 {
                progress.completedUnitCount = Int64(done)
            }
            let elapsed = (DispatchTime.now().uptimeNanoseconds - started.uptimeNanoseconds) / 1_000_000
            if arcforge_shortcuts_job_priority(job.pointer, basePriority(), elapsed) != 0 && !reported {
                reported = true
                log.notice("Shortcuts stopped waiting; the job is canceled")
            }
            usleep(250_000)
        }
    }
}
