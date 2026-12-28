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
            do { try await run(text, in: session) } catch { answer = "failed: \(error.localizedDescription)" }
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
            let products = session.allTransactions().map { $0.productIdentifier }
            let expected = Array(words.dropFirst())
            guard products == expected else {
                throw NSError(domain: "StoreSession", code: 1, userInfo: [
                    NSLocalizedDescriptionKey: "Expected \(expected), found \(products)"
                ])
            }
        case "current":
            // Check the grant in the independent host before launch or after sync.
            // Recorded purchases can include refunds. Do not equate history
            // with a current entitlement.
            let expected = try XCTUnwrap(words.last)
            var unverified = false
            // StoreKit can publish a verified entitlement slightly after
            // StoreKitTest reports a successful purchase or approval.
            for _ in 0..<50 {
                for await result in Transaction.currentEntitlements {
                    switch result {
                    case .verified(let transaction):
                        if transaction.productID == expected && transaction.revocationDate == nil { return }
                    case .unverified(let transaction, _):
                        if transaction.productID == expected { unverified = true }
                    }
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
                if session.allTransactions().contains(where: {
                    $0.productIdentifier == words[1] && $0.pendingAskToBuyConfirmation
                }) { return }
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
                // Xcode 27.2 can expose a failed request as a verified,
                // unrevoked entitlement. The app is closed for this step.
                // Remove only that failed fixture from the local receipt.
                if let declined = session.allTransactions().first(where: { $0.identifier == request.identifier }) {
                    guard declined.state == .failed && declined.productIdentifier == words[1] else {
                        throw NSError(domain: "StoreSession", code: 4, userInfo: [
                            NSLocalizedDescriptionKey: "The test store did not decline \(words[1])"
                        ])
                    }
                    try session.deleteTransaction(identifier: declined.identifier)
                }
            }
        case "cancel-purchase":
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
