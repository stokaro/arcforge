import SwiftUI

/// An empty program with the bundle ID of ArcForge. StoreKit opens its test
/// store only for a program that Xcode tests, and then for every program with
/// this bundle ID.
@main struct Host: App {
    var body: some Scene { WindowGroup { Text("Test store of ArcForge") } }
}
