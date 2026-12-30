# The store of ArcForge

`arcforge-store-macos` has the trial and the purchases of the ArcForge
application from the Mac App Store (#1162). What each level has is in the
[decision about the levels](../../docs/decisions/levels.md).

| Part | What it does |
| --- | --- |
| `swift/Store.swift` | Asks StoreKit 2 for the products and for what is owned, buys, restores and follows changes |
| `swift/StoreWindow.swift` | The window with what each level has and costs |
| `include/arcforge_store.h` | What both parts call from each other |
| `src/lib.rs` | Decides which level the purchases give, and sets it in the core |
| `src/abi.rs` | The calls between the parts: the crate's only unsafe code |
| `build.rs` | Compiles the Swift part, only for macOS with `arcforge_variant="app-store"` |

StoreKit 2 has no interface for other languages, so this part is in Swift. Every
other build has only the Rust part: `start` and `show` do nothing there, no menu
has the command, and no Swift compiler is needed.

## What a purchase gives

| Owned | Level |
| --- | --- |
| Nothing | Free |
| Trial, for 14 days from its start | Ultimate |
| Pro | Pro |
| Ultimate, or Pro and the upgrade | Ultimate |
| The upgrade, after Pro was refunded | Pro |

The upgrade costs only the difference, so it gives Ultimate only together with
Pro. If Pro is refunded first, the app offers Pro to complete the existing
upgrade and explains why. It never offers to sell the same upgrade twice.
The trial can be started once, also by owners of Pro, who keep Pro when it
ends. Buying Pro takes no day of a running trial away. StoreKit keeps what was bought
on the Mac, so it works without a network. A refund, a purchase on another Mac
and an approval by a parent arrive while ArcForge runs. The end of the trial does
as well. An open archive keeps what it could do when it was opened.

An [Ask to Buy request](https://developer.apple.com/documentation/storekit/testing-ask-to-buy-in-the-sandbox-environment)
leaves the current level and controls available. StoreKit sends a transaction
on approval and no update on decline. The window therefore returns to the
current offer without a persistent waiting message. A second click on the
same offer in that window explains how to retry without sending a duplicate
request. Reopening the window allows another attempt. The app never writes
the submitted IDs to disk or uses them as proof of ownership.

Canceling a purchase
also leaves the offer available, whether StoreKit returns a cancellation
result or throws a cancellation error.

## Restore Purchases

Only a press on Restore Purchases calls `AppStore.sync()`. The same
[product-specific entitlement query](https://developer.apple.com/documentation/storekit/transaction/currententitlements%28for%3A%29)
runs on launch, after sync and on a transaction update. On macOS versions
before 15.4, use the [single-result method](https://developer.apple.com/documentation/storekit/transaction/currententitlement%28for%3A%29).
Accept a verified non-consumable only when its product identifier matches
and StoreKit has not revoked it. Neither the previous level nor the test
store's history establishes a current entitlement.

Each refresh reports its own verification result. A failed verification
keeps independently verified grants and offers another check. A complete
scan with no grants can report an empty account. If a previously owned paid
level is missing, a lower level or a running trial cannot turn that loss
into a successful restore. The message rules live in
[`EntitlementRead.swift`](swift/EntitlementRead.swift). The
[standalone checks](../../scripts/check_macos_restore.swift) cover all
108 combinations of prior and current ownership, trial and scan status.

The packaged test checks an Ultimate purchase across relaunch and restore,
then an empty account. It checks the test store independently for a second
charge. If restore loses the purchase, the XCTest host also checks its own
view of current entitlements before reporting the failure.
It also buys Pro during a running trial and checks that the original
deadline stays visible until expiration, then checks the Pro actions in
the same window. These checks use Xcode's local store.

## The network

The agent of macOS for the App Store makes the connections. ArcForge has no
permission to use the network and needs none. A small sandboxed application got
the same answers with and without the permission on macOS 15, 26 and 27, while its
own connection was refused
([run](https://github.com/stokaro/arcforge/actions/runs/52117440912)).
