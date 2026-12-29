import AppKit
import StoreKit

/// A second client for Xcode's temporary store. Keep the purchase out of
/// the XCTest process that services it. The test host checks its ledger
/// and entitlements before resetting the fixture for ArcForge.
@main struct CancellationControl {
    private static let pro = "com.stokaro.arcforge.pro"

    private static func testProduct() async throws -> Product {
        let prices: [String: Int] = [
            pro: 111, "com.stokaro.arcforge.ultimate": 333,
            "com.stokaro.arcforge.ultimate.upgrade": 222, "com.stokaro.arcforge.trial": 0
        ]
        let products = try await Product.products(for: Array(prices.keys))
        guard products.count == prices.count, Set(products.map(\.id)) == Set(prices.keys),
              products.allSatisfy({ product in
                  product.type == .nonConsumable &&
                      prices[product.id].map { Decimal($0) / 100 == product.price } == true
              }), let offer = products.first(where: { $0.id == pro }) else {
            throw ControlFailure.wrongStore
        }
        return offer
    }

    private enum ControlFailure: Error {
        case wrongStore, unexpectedPurchase
    }

    @MainActor static func main() async {
        do {
            guard Bundle.main.bundleIdentifier == "com.stokaro.arcforge",
                  ProcessInfo.processInfo.environment["RUNNER_ENVIRONMENT"] == "github-hosted",
                  ProcessInfo.processInfo.environment["GITHUB_ACTIONS"] == "true" else {
                throw ControlFailure.wrongStore
            }
            _ = NSApplication.shared
            let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 200),
                                  styleMask: [.titled], backing: .buffered, defer: true)
            window.title = "StoreKit cancellation control"
            window.makeKeyAndOrderFront(nil)
            _ = try await testProduct()
            try await AppStore.sync()
            let product = try await testProduct()
            do {
                let result: Product.PurchaseResult
                if #available(macOS 15.2, *) {
                    result = try await product.purchase(confirmIn: window)
                } else {
                    result = try await product.purchase()
                }
                guard case .userCancelled = result else { throw ControlFailure.unexpectedPurchase }
                print("userCancelled")
            } catch StoreKitError.userCancelled {
                print("userCancelled")
            } catch let error as StoreKitError {
                let reported = error as NSError
                print("\(reported.domain)/\(reported.code) \(error.localizedDescription)")
            }
        } catch {
            print("StoreKit control failed: \(error)")
            exit(1)
        }
    }
}
