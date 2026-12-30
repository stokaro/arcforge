import Foundation

// Check the labels independently of StoreKit or any account. A partial
// set of verified grants can accompany a transaction that failed verification.
@main
struct CheckMacRestore {
    static func main() {
        do { try runChecks() } catch { print(error); exit(1) }
    }

    static func runChecks() throws {
        struct Failure: Error { let line: Int }
        func check(_ condition: Bool, line: Int = #line) throws {
            if !condition { throw Failure(line: line) }
        }
        let states = [Level.free, .pro, .ultimate].flatMap { level in
            [false, true].map { RestoreAccess(owned: level, trial: $0) }
        }
        for previous in states {
            for current in states {
                let restored = EntitlementRead.complete.restoreNotice(previous: previous, current: current)
                switch (previous.owned, current.owned) {
                case (.pro, .free), (.ultimate, .free), (.ultimate, .pro):
                    // A trial or a lower paid grant must not hide a missing purchase.
                    try check(restored.isProblem && restored.text.contains("did not confirm your previous purchase"))
                case (.free, .free) where !current.trial:
                    if previous.trial {
                        try check(restored.isProblem && restored.text.contains("did not confirm"))
                    } else {
                        try check(!restored.isProblem && restored.text.contains("no purchase of ArcForge"))
                    }
                default:
                    try check(!restored.isProblem && restored.text == "Your purchases are restored.")
                }
                let failed = EntitlementRead.unverified.restoreNotice(previous: previous, current: current)
                try check(failed.isProblem && failed.text.contains("could not verify") && failed.text.contains("Restore Purchases"))
                try check(!failed.text.contains("no purchase") && !failed.text.contains("are restored"))
                let missing = EntitlementRead.unavailable.restoreNotice(previous: previous, current: current)
                try check(missing.isProblem && missing.text.contains("could not check"))
                try check(missing != failed && missing != restored)
            }
        }
        print("Checked 108 restore outcomes")
    }
}
