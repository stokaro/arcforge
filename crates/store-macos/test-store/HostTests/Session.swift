import AppKit
import StoreKit
import StoreKitTest
import XCTest

/// Apple's local test store for the packaged ArcForge. It needs no account and
/// no network, and nothing is bought. scripts/check_macos_store_purchases.py
/// starts it; the replay writes its commands into a folder, one after the other.
final class Session: XCTestCase {
    func testStore() async throws {
        let folder = URL(fileURLWithPath: try XCTUnwrap(ProcessInfo.processInfo.environment["ARCFORGE_TEST_STORE"]))
        let file = try XCTUnwrap(Bundle(for: Self.self).url(forResource: "Store", withExtension: "storekit"))
        let session = try SKTestSession(contentsOf: file)
        session.resetToDefaultState()
        session.disableDialogs = true
        session.clearTransactions()
        let seed = folder.appendingPathComponent("seed")
        if FileManager.default.fileExists(atPath: seed.path) {
            let product = try String(contentsOf: seed, encoding: .utf8)
            // A recorded purchase alone does not establish that the account
            // already owns it when a new document samples its capabilities.
            try await run("buy \(product) 60", in: session)
            try await run("only \(product)", in: session)
            try await run("current \(product)", in: session)
        }
        try Data().write(to: folder.appendingPathComponent("ready"))
        var number = 1
        while true {
            let command = folder.appendingPathComponent("\(number)")
            guard let text = try? String(contentsOf: command, encoding: .utf8) else {
                try await Task.sleep(nanoseconds: 200_000_000)
                continue
            }
            var answer = "done"
            do {
                if text == "control-cancel" {
                    let result = try await cancellationControl("com.stokaro.arcforge.pro", in: session) { stage in
                        try Data(stage.utf8).write(to: folder.appendingPathComponent("control-stage"), options: .atomic)
                    }
                    try Data(result.utf8).write(to: folder.appendingPathComponent("control-result"), options: .atomic)
                } else {
                    try await run(text, in: session)
                }
            } catch { answer = "failed: \(error.localizedDescription)" }
            try Data(answer.utf8).write(to: folder.appendingPathComponent("\(number).answer"), options: .atomic)
            if text == "end" { return }
            number += 1
        }
    }

    // Ask StoreKit directly, without the ArcForge client, on a fresh
    // account. Never infer cancellation from a failed transaction.
    @MainActor private func cancellationControl(
        _ id: String, in session: SKTestSession, progress: (String) throws -> Void
    ) async throws -> String {
        try progress("reset")
        try await run("clear", in: session)
        try await run("cancel-purchase", in: session)
        try progress("products")
        let products = try await Product.products(for: [id])
        let product = try XCTUnwrap(products.first { $0.id == id && $0.price == Decimal(111) / 100 })
        try progress("sync")
        try await AppStore.sync()
        try await run("only", in: session)
        try progress("purchase")
        let response: String
        do {
            let result: Product.PurchaseResult
            if #available(macOS 15.2, *) {
                let window = try XCTUnwrap(NSApplication.shared.windows.first { $0.isVisible })
                result = try await product.purchase(confirmIn: window)
            } else {
                result = try await product.purchase()
            }
            guard case .userCancelled = result else {
                throw NSError(domain: "StoreSession", code: 7, userInfo: [
                    NSLocalizedDescriptionKey: "The cancellation control returned a purchase or pending request"
                ])
            }
            response = "userCancelled"
        } catch StoreKitError.userCancelled {
            response = "userCancelled"
        } catch let error as StoreKitError {
            let reported = error as NSError
            response = "\(reported.domain)/\(reported.code) \(error.localizedDescription)"
        }
        try progress("entitlements")
        try await run("canceled \(id)", in: session)
        return response
    }

    private func run(_ command: String, in session: SKTestSession) async throws {
        let words = command.split(separator: " ").map(String.init)
        func transaction(_ product: String) throws -> SKTestTransaction {
            try XCTUnwrap(session.allTransactions().last { $0.productIdentifier == product })
        }
        switch words[0] {
        case "end":
            break
        case "clear":
            session.resetToDefaultState()
            session.disableDialogs = true
            session.clearTransactions()
        // Bought on another Mac, so many seconds ago.
        case "buy":
            let date = Date(timeIntervalSinceNow: -(try XCTUnwrap(Double(words[2]))))
            try await session.buyProduct(identifier: words[1], options: [.purchaseDate(date)])
        case "only":
            let records = session.allTransactions()
            let products = records.map { $0.productIdentifier }.sorted()
            let expected = words.dropFirst().sorted()
            guard products == expected, records.allSatisfy({
                $0.state == .purchased && !$0.pendingAskToBuyConfirmation && $0.cancelDate == nil
            }) else {
                let states = records.map { "\($0.productIdentifier) state=\($0.state.rawValue) pending=\($0.pendingAskToBuyConfirmation) refunded=\($0.cancelDate != nil)" }
                throw NSError(domain: "StoreSession", code: 1, userInfo: [
                    NSLocalizedDescriptionKey: "Expected purchases \(expected), found \(states)"
                ])
            }
        case "canceled":
            // The store was empty immediately before this attempt. macOS
            // 15 can keep the failed transaction in its history. Do not
            // delete it or relax the separate "only" purchase checks.
            let product = try XCTUnwrap(words.last)
            let records = session.allTransactions()
            guard records.count <= 1, records.allSatisfy({
                $0.productIdentifier == product && $0.state == .failed
                    && !$0.pendingAskToBuyConfirmation && $0.cancelDate == nil
            }) else {
                let states = records.map { "\($0.productIdentifier) state=\($0.state.rawValue) pending=\($0.pendingAskToBuyConfirmation)" }
                throw NSError(domain: "StoreSession", code: 5, userInfo: [
                    NSLocalizedDescriptionKey: "Unexpected history after canceling \(product) \(states)"
                ])
            }
            let unexpected = NSError(domain: "StoreSession", code: 6, userInfo: [
                NSLocalizedDescriptionKey: "Canceling \(product) left a current entitlement"
            ])
            if #available(macOS 15.4, *) {
                for await _ in Transaction.currentEntitlements(for: product) { throw unexpected }
            } else if await Transaction.currentEntitlement(for: product) != nil {
                throw unexpected
            }
        case "current":
            // Check the grant in the independent host before launch or after sync.
            // Recorded purchases can include refunds. Do not equate history
            // with a current entitlement.
            let expected = try XCTUnwrap(words.last)
            var unverified = false
            func granted(_ result: VerificationResult<Transaction>) -> Bool {
                switch result {
                case .verified(let transaction):
                    return transaction.productID == expected
                        && transaction.productType == .nonConsumable
                        && transaction.revocationDate == nil
                case .unverified(let transaction, _):
                    if transaction.productID == expected { unverified = true }
                    return false
                }
            }
            // The aggregate sequence can stay empty in the test host
            // after a purchase. Ask for this product just as a newly
            // launched app would. A ledger entry alone is insufficient.
            for _ in 0..<150 {
                if #available(macOS 15.4, *) {
                    for await result in Transaction.currentEntitlements(for: expected) {
                        if granted(result) { return }
                    }
                } else if let result = await Transaction.currentEntitlement(for: expected),
                          granted(result) {
                    return
                }
                try await Task.sleep(nanoseconds: 100_000_000)
            }
            let state = unverified ? "unverified" : "missing"
            throw NSError(domain: "StoreSession", code: 2, userInfo: [
                NSLocalizedDescriptionKey: "The test host found the current entitlement for \(expected) \(state)"
            ])
        case "refund":
            try session.refundTransaction(identifier: transaction(words[1]).identifier)
        case "approval":
            session.askToBuyEnabled = words[1] == "on"
        case "pending":
            // Only the test store knows whether an Ask to Buy request is
            // outstanding. A decline sends no transaction to the app.
            for _ in 0..<100 {
                let outstanding = session.allTransactions().filter {
                    $0.productIdentifier == words[1] && $0.pendingAskToBuyConfirmation
                }
                if outstanding.count == 1 { return }
                if outstanding.count > 1 {
                    throw NSError(domain: "StoreSession", code: 3, userInfo: [
                        NSLocalizedDescriptionKey: "Duplicate pending request for \(words[1])"
                    ])
                }
                try await Task.sleep(nanoseconds: 100_000_000)
            }
            throw NSError(domain: "StoreSession", code: 3, userInfo: [
                NSLocalizedDescriptionKey: "No pending request for \(words[1])"
            ])
        case "approve", "decline":
            let request = try XCTUnwrap(session.allTransactions().last {
                $0.productIdentifier == words[1] && $0.pendingAskToBuyConfirmation
            })
            if words[0] == "approve" {
                try session.approveAskToBuyTransaction(identifier: request.identifier)
            } else {
                try session.declineAskToBuyTransaction(identifier: request.identifier)
                // A successful call can precede the change to the test ledger.
                // Only act on the same product and request. Never remove a
                // still-pending or purchased transaction to make this pass.
                var observed = "unknown"
                for _ in 0..<100 {
                    guard let record = session.allTransactions().first(where: {
                        $0.identifier == request.identifier && $0.productIdentifier == words[1]
                    }) else { return }
                    // macOS 15 leaves the declined request in .deferred
                    // with its confirmation flag cleared. macOS 27 reports
                    // .failed but can also emit a synthetic verified update.
                    // The app is closed for this step on both systems.
                    if !record.pendingAskToBuyConfirmation,
                       record.state == .failed || record.state == .deferred {
                        try session.deleteTransaction(identifier: record.identifier)
                        return
                    }
                    observed = "state=\(record.state.rawValue), pending=\(record.pendingAskToBuyConfirmation)"
                    try await Task.sleep(nanoseconds: 100_000_000)
                }
                throw NSError(domain: "StoreSession", code: 4, userInfo: [
                    NSLocalizedDescriptionKey: "The test store did not decline \(words[1]) (\(observed))"
                ])
            }
        case "cancel-purchase":
            // Configure the test store before the new client connects.
            // Hosted Macs cannot present a real account confirmation.
            try await session.setSimulatedError(.generic(.userCancelled), forAPI: .purchase)
        case "network":
            let error: StoreKitError? = words[1] == "off" ? .networkError(URLError(.notConnectedToInternet)) : nil
            try await session.setSimulatedError(error.map { .generic($0) }, forAPI: .loadProducts)
            try await session.setSimulatedError(error.map { .generic($0) }, forAPI: .purchase)
        default:
            throw XCTSkip("unknown command \(command)")
        }
    }
}
