enum Level: Int32, Comparable {
    case free, pro, ultimate

    static func < (one: Level, other: Level) -> Bool { one.rawValue < other.rawValue }
}

/// A running trial can give Ultimate features even after a paid grant disappears.
struct RestoreAccess {
    let owned: Level
    let trial: Bool

    var active: Bool { owned > .free || trial }
}

/// What the window says below its buttons.
struct Notice: Equatable {
    let text: String
    var isProblem = false

    static let alreadyRequested = Notice(
        text: "You already requested this purchase. To try again, close and reopen this window."
    )
}

/// The outcome belongs to one scan. A later refresh must not change
/// whether the scan that followed Restore Purchases succeeded.
enum EntitlementRead {
    case complete, unverified, unavailable

    func restoreNotice(previous: RestoreAccess, current: RestoreAccess) -> Notice {
        switch self {
        case .unverified:
            return Notice(text: "macOS could not verify one or more purchases with the App Store. "
                + "Choose Restore Purchases to check again.", isProblem: true)
        case .unavailable:
            return Notice(text: "ArcForge could not check your purchases. Choose Restore Purchases to try again.",
                          isProblem: true)
        case .complete:
            if current.owned < previous.owned || (previous.active && !current.active) {
                // A different Apple Account or a revocation can remove a previous grant.
                return Notice(text: "The App Store did not confirm your previous purchase. "
                    + "Check the Apple Account signed in to the App Store and try again.", isProblem: true)
            }
            if current.active {
                return Notice(text: "Your purchases are restored.")
            }
            return Notice(text: "The App Store has no purchase of ArcForge for this Apple Account.")
        }
    }
}
