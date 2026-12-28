// StoreKit 2 for ArcForge. This part knows the App Store; what a purchase gives
// is decided in src/lib.rs.
//
// Every request goes through the agent of macOS for the App Store, so ArcForge
// needs no permission to use the network.

import AppKit
import StoreKit
import SwiftUI

/// The products, from src/lib.rs.
struct Offer: Decodable {
    let trial, pro, ultimate, upgrade: String
    let trialDays: Int

    var all: [String] { [trial, pro, ultimate, upgrade] }
}

/// What src/lib.rs reads.
private struct Facts: Encodable {
    struct Purchase: Encodable {
        let product: String
        let boughtAt: Int64
    }

    let purchases: [Purchase]
    let trialOffered: Bool
}

enum Level: Int32, Comparable {
    case free, pro, ultimate

    static func < (one: Level, other: Level) -> Bool { one.rawValue < other.rawValue }
}

/// What the window says below its buttons.
struct Notice: Equatable {
    let text: String
    var isProblem = false

    static let alreadyRequested = Notice(
        text: "You already requested this purchase. To try again, close and reopen this window."
    )
}

@MainActor
final class Store: ObservableObject {
    static var shared: Store?

    /// The prices of the products as the App Store writes them.
    enum Prices: Equatable {
        case loading
        case known([String: String])
        /// The App Store did not answer, or it has no products for this app.
        case unavailable
    }

    let offer: Offer
    private var products: [String: Product] = [:]
    // Only this class changes these. The window reads them.
    @Published var prices = Prices.loading
    @Published var level = Level.free
    @Published var owned = Level.free
    // An upgrade left after refunding Pro still grants Pro features, but
    // the missing product to complete the pair is Pro, never another upgrade.
    @Published private(set) var needsBase = false
    @Published var trialCanStart = false
    @Published var trialEnds: Date?
    /// A purchase or a restore runs, and its product. Restoring has an empty one.
    @Published var working: String?
    @Published var notice: Notice?
    // Record a submission, never an entitlement or a claim that the
    // request is still pending. Declines have no callback.
    private var submitted: Set<String> = []
    private var presentation = UUID()

    func beginPresentation() {
        presentation = UUID()
        submitted.removeAll()
        notice = nil
    }
    /// The level of the file that the window was opened for, and a sentence that
    /// names its format.
    @Published var wanted: Level?
    @Published var reason = ""

    private var follows: Task<Void, Never>?
    // Current entitlements are an async sequence. A refund may arrive while
    // we are iterating. Publish snapshots in request order, including restores.
    private var pendingRefresh: Task<Void, Never>?
    private var trialTimer: Task<Void, Never>?

    init(offer: Offer) {
        self.offer = offer
    }

    /// Follow purchases from now on. They can come from another Mac, from a
    /// question to a parent, and as a refund.
    func start() {
        follows = Task { [weak self] in
            for await update in Transaction.updates {
                await self?.handle(update)
            }
        }
        Task {
            // What was bought is known without a network.
            await refresh()
            for await pending in Transaction.unfinished {
                await handle(pending)
            }
            await loadPrices()
        }
    }

    private func handle(_ result: VerificationResult<StoreKit.Transaction>) async {
        guard case .verified(let transaction) = result, offer.all.contains(transaction.productID) else { return }
        await refresh()
        await transaction.finish()
    }

    func loadPrices() async {
        if products.isEmpty { prices = .loading }
        do {
            let found = try await Product.products(for: offer.all)
            products = Dictionary(uniqueKeysWithValues: found.compactMap { product in
                guard product.type == .nonConsumable, offer.all.contains(product.id),
                      product.id == offer.trial ? product.price == 0 : product.price > 0 else { return nil }
                return (product.id, product)
            })
        } catch {
            // Do not offer a stale price from a previous storefront.
            products.removeAll()
        }
        prices = products.isEmpty ? .unavailable : .known(products.mapValues(\.displayPrice))
        await refresh()
    }

    func price(_ id: String) -> String? {
        if case .known(let prices) = prices { prices[id] } else { nil }
    }

    /// Say what is owned now, and take over what it gives.
    func refresh() async {
        let previous = pendingRefresh
        let request = Task {
            await previous?.value
            await readEntitlements()
        }
        pendingRefresh = request
        await request.value
    }

    private func readEntitlements() async {
        var purchases: [Facts.Purchase] = []
        // A global currentEntitlements scan came back empty after sync in
        // the macOS 15 test store. Ask for the current grants for our four
        // IDs directly. This also works before the price list arrives.
        for id in offer.all {
            func collect(_ result: VerificationResult<StoreKit.Transaction>) {
                guard case .verified(let transaction) = result,
                      transaction.productID == id, transaction.productType == .nonConsumable,
                      transaction.revocationDate == nil else { return }
                let boughtAt = Int64(transaction.originalPurchaseDate.timeIntervalSince1970 * 1000)
                purchases.append(.init(product: id, boughtAt: boughtAt))
            }
            if #available(macOS 15.4, *) {
                for await result in Transaction.currentEntitlements(for: id) { collect(result) }
            } else if let result = await Transaction.currentEntitlement(for: id) {
                collect(result)
            }
        }
        // The trial must explain the cost of keeping the paid features
        // before it starts. Only Pro owners can buy the upgrade.
        let purchased = Set(purchases.map(\.product))
        submitted.subtract(purchased)
        let missingBase = purchased.contains(offer.upgrade) && !purchased.contains(offer.pro)
            && !purchased.contains(offer.ultimate)
        let priced = missingBase ? products[offer.pro] != nil
            : purchased.contains(offer.pro) ? products[offer.upgrade] != nil
            : products[offer.pro] != nil && products[offer.ultimate] != nil
        let facts = Facts(purchases: purchases, trialOffered: priced && products[offer.trial] != nil)
        let encoder = JSONEncoder()
        encoder.keyEncodingStrategy = .convertToSnakeCase
        guard let data = try? encoder.encode(facts) else { return }
        var state = arcforge_store_state()
        String(decoding: data, as: UTF8.self).withCString { arcforge_store_changed($0, &state) }
        let current = Level(rawValue: state.level) ?? .free
        let purchasedLevel = Level(rawValue: state.owned) ?? .free
        let end = state.trial == 2 ? Date(timeIntervalSince1970: Double(state.trial_until) / 1000) : nil
        // A confirmation must not outlive the purchase
        // it described. Leave focus and trial timing alone on a no-op refresh.
        if current != level || purchasedLevel != owned || needsBase != missingBase || end != trialEnds {
            notice = nil
        }
        if current != level { level = current }
        if purchasedLevel != owned { owned = purchasedLevel }
        if needsBase != missingBase { needsBase = missingBase }
        if trialCanStart != (state.trial == 1) { trialCanStart = state.trial == 1 }
        if trialEnds != end {
            trialEnds = end
            waitForTheEndOfTheTrial()
        }
    }

    /// The trial also ends while ArcForge runs, and while the Mac sleeps.
    private func waitForTheEndOfTheTrial() {
        trialTimer?.cancel()
        guard let end = trialEnds else { return }
        trialTimer = Task { [weak self] in
            while Date() < end {
                // Short steps, because the time of a sleep does not count.
                let seconds = min(max(end.timeIntervalSinceNow, 1), 600)
                try? await Task.sleep(nanoseconds: UInt64(seconds * 1e9))
                if Task.isCancelled { return }
            }
            await self?.refresh()
        }
    }

    func buy(_ id: String, in window: NSWindow?) async {
        guard working == nil, let product = products[id] else { return }
        // A refund or a purchase on another Mac can change the offer between
        // drawing the button and dispatching its action.
        switch id {
        case offer.trial: guard trialCanStart else { return }
        case offer.upgrade: guard owned == .pro && !needsBase else { return }
        case offer.ultimate: guard owned == .free else { return }
        case offer.pro: guard owned == .free || needsBase else { return }
        default: return
        }
        guard !submitted.contains(id) else {
            notice = .alreadyRequested
            return
        }
        let startedIn = presentation
        let required: Level = id == offer.pro && !needsBase ? .pro : .ultimate
        working = id
        notice = nil
        defer { working = nil }
        do {
            switch try await purchase(product, in: window) {
            case .success(.verified(let transaction)):
                guard transaction.productID == id else { return }
                await refresh()
                await transaction.finish()
                let delivered = id == offer.trial ? trialEnds != nil : owned >= required && !needsBase
                if !delivered {
                    notice = Notice(text: "The purchase is not active. Choose Restore Purchases to check again.", isProblem: true)
                } else if id != offer.trial {
                    // The running trial already has a persistent label with its end date.
                    notice = Notice(text: owned == .pro
                        ? "Thank you. You have ArcForge Pro."
                        : "Thank you. You have ArcForge Ultimate.")
                }
            case .success(.unverified):
                notice = Notice(text: "macOS could not verify this purchase with the App Store, so it has no effect. "
                    + "Choose Restore Purchases to ask again.", isProblem: true)
            case .pending:
                // A sheet may return after its original window was closed.
                if presentation == startedIn { submitted.insert(id) }
            case .userCancelled:
                break
            @unknown default:
                break
            }
        } catch StoreKitError.userCancelled {
            // Cancellation can also arrive as a thrown error.
        } catch {
            notice = Notice(text: explanation(of: error), isProblem: true)
        }
    }

    private func purchase(_ product: Product, in window: NSWindow?) async throws -> Product.PurchaseResult {
        if #available(macOS 15.2, *), let window {
            return try await product.purchase(confirmIn: window)
        }
        return try await product.purchase()
    }

    /// Ask the App Store again. macOS asks for the password of the Apple
    /// Account, so this happens only for the button.
    func restore() async {
        guard working == nil else { return }
        let hadPurchase = owned > .free || trialEnds != nil
        working = ""
        notice = nil
        defer { working = nil }
        do {
            try await AppStore.sync()
            await loadPrices()
            if owned > .free || trialEnds != nil {
                notice = Notice(text: "Your purchases are restored.")
            } else if hadPurchase {
                // A different Apple Account or a revocation can remove a
                // previous entitlement. Never turn its old value into a grant.
                notice = Notice(text: "The App Store did not confirm your previous purchase. "
                    + "Check the Apple Account signed in to the App Store and try again.", isProblem: true)
            } else {
                notice = Notice(text: "The App Store has no purchase of ArcForge for this Apple Account.")
            }
        } catch StoreKitError.userCancelled {
        } catch {
            notice = Notice(text: explanation(of: error), isProblem: true)
        }
    }

    var endOfTrial: String {
        trialEnds.map { $0.formatted(date: .long, time: .shortened) } ?? ""
    }

    private func explanation(of error: Error) -> String {
        switch error {
        case StoreKitError.networkError:
            "The App Store did not answer. Check the network connection and try again."
        case StoreKitError.notAvailableInStorefront, Product.PurchaseError.productUnavailable:
            "The App Store does not offer this in your country or region."
        case Product.PurchaseError.purchaseNotAllowed:
            "This Mac does not allow purchases. Look in System Settings, Screen Time."
        default:
            "The App Store could not do this: \(error.localizedDescription)"
        }
    }
}

/// `offer` is the JSON of `Offer` in src/lib.rs. Called once, on the main thread.
@_cdecl("arcforge_store_start")
public func arcforgeStoreStart(_ offer: UnsafePointer<CChar>) {
    let data = Data(String(cString: offer).utf8)
    let decoder = JSONDecoder()
    decoder.keyDecodingStrategy = .convertFromSnakeCase
    guard let offer = try? decoder.decode(Offer.self, from: data) else { return }
    Task { @MainActor in
        guard Store.shared == nil else { return }
        let store = Store(offer: offer)
        Store.shared = store
        store.start()
    }
}

/// `wanted` is the number of a level, or -1. `reason` says why it is wanted.
@_cdecl("arcforge_store_show")
public func arcforgeStoreShow(_ wanted: Int32, _ reason: UnsafePointer<CChar>) {
    let reason = String(cString: reason)
    Task { @MainActor in
        guard let store = Store.shared else { return }
        store.wanted = Level(rawValue: wanted)
        store.reason = reason
        StoreWindow.show(store)
    }
}
