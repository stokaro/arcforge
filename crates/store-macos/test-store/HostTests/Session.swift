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
            try await session.buyProduct(identifier: product)
            try await run("only \(product)", in: session)
            try await run("grants \(product)", in: session)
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
            do { try await run(text, in: session) }
            catch { answer = "failed: \(error.localizedDescription)" }
            try Data(answer.utf8).write(to: folder.appendingPathComponent("\(number).answer"), options: .atomic)
            if text == "end" { return }
            number += 1
        }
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
        case "grants":
            // A reset or deletion can reach the ledger before it reaches
            // StoreKit 2. Wait for the entire fixture, including the absence
            // of a previous upgrade. A duplicate Pro is also a stale result.
            let expected = words.dropFirst().sorted()
            let products = ["com.stokaro.arcforge.pro", "com.stokaro.arcforge.ultimate",
                            "com.stokaro.arcforge.ultimate.upgrade", "com.stokaro.arcforge.trial"]
            var observed: [String] = []
            var lastMatch: [UInt64]?
            let deadline = Date().addingTimeInterval(30)
            repeat {
                observed.removeAll()
                var ids: [UInt64] = []
                for product in products {
                    func collect(_ result: VerificationResult<Transaction>) {
                        guard case .verified(let transaction) = result,
                              transaction.productID == product,
                              transaction.productType == .nonConsumable else {
                            observed.append("unverified \(product)")
                            return
                        }
                        if transaction.revocationDate == nil {
                            observed.append(product)
                            ids.append(transaction.id)
                        }
                    }
                    if #available(macOS 15.4, *) {
                        for await result in Transaction.currentEntitlements(for: product) { collect(result) }
                    } else if let result = await Transaction.currentEntitlement(for: product) {
                        collect(result)
                    }
                }
                // A previously cleared upgrade can reappear on a second
                // read. Require two complete snapshots of the same grants.
                if observed.sorted() == expected {
                    if lastMatch == ids { return }
                    lastMatch = ids
                } else {
                    lastMatch = nil
                }
                try await Task.sleep(nanoseconds: 200_000_000)
            } while Date() < deadline
            throw NSError(domain: "StoreSession", code: 7, userInfo: [
                NSLocalizedDescriptionKey: "Expected current grants \(expected), found \(observed)"
            ])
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
