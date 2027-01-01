// The window with what each level of ArcForge has and costs. It opens from the
// menu and from a file above the level, never by itself.

import AppKit
import StoreKit
import SwiftUI

/// Command-W closes this window. The menu command is for the archive behind it.
private final class LevelsWindow: NSWindow {
    private var refresh: Task<Void, Never>?

    /// Updates are delivered asynchronously. While the user is looking at
    /// the offers, also reconcile with StoreKit's local entitlement list.
    /// This does not start a store sync or ask the user to sign in.
    func follow(_ store: Store) {
        refresh?.cancel()
        refresh = Task { [weak self] in
            while !Task.isCancelled, self?.isVisible == true {
                if store.working == nil { await store.refresh() }
                do { try await Task.sleep(nanoseconds: 10_000_000_000) } catch { return }
            }
        }
    }

    override func close() {
        refresh?.cancel()
        refresh = nil
        super.close()
    }

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        let command = event.modifierFlags.intersection(.deviceIndependentFlagsMask) == .command
        if command, event.charactersIgnoringModifiers == "w" {
            performClose(nil)
            return true
        }
        return super.performKeyEquivalent(with: event)
    }

    override func cancelOperation(_ sender: Any?) {
        performClose(sender)
    }
}

@MainActor
enum StoreWindow {
    private static var window: LevelsWindow?

    static func show(_ store: Store) {
        if window == nil {
            let made = LevelsWindow(contentRect: .zero, styleMask: [.titled, .closable], backing: .buffered, defer: true)
            made.title = "ArcForge Pro and Ultimate"
            made.identifier = NSUserInterfaceItemIdentifier("ArcForgeLevels")
            made.isReleasedWhenClosed = false
            let content = NSHostingController(rootView: LevelsView(store: store) { [weak made] in made })
            made.contentViewController = content
            // Center the laid-out content. Centering the initial zero-sized
            // window puts the rightmost purchase button off a small display.
            made.setContentSize(content.view.fittingSize)
            made.center()
            window = made
        }
        if window?.isVisible != true { store.beginPresentation() }
        store.notice = nil
        if store.prices == .unavailable { Task { await store.loadPrices() } }
        NSApp.activate(ignoringOtherApps: true)
        window?.makeKeyAndOrderFront(nil)
        window?.follow(store)
    }
}

/// What a level has. The table of the owner is in docs/decisions/levels.md.
private struct LevelText {
    let level: Level
    let name: String
    let points: [String]

    static let all = [
        LevelText(level: .free, name: "ArcForge", points: [
            "Opens ZIP, TAR, TAR.GZ and TAR.XZ",
            "Creates ZIP and TAR archives",
            "Opens ZIP files with a password",
            "Previews files, also in the Finder",
        ]),
        LevelText(level: .pro, name: "ArcForge Pro", points: [
            "Opens RAR, 7z, ISO, DMG, CAB and all other ordinary archives",
            "Changes archives: add, delete, rename and edit files",
            "Creates 7z and RAR, with passwords, parts and recovery data",
            "Repairs, converts and uses presets",
        ]),
        LevelText(level: .ultimate, name: "ArcForge Ultimate", points: [
            "Everything in Pro",
            "Disks of virtual machines and file systems",
            "Windows installers and firmware",
            "Mail from Outlook and other programs",
            "Archives of games",
        ]),
    ]
}

private extension View {
    /// The one button that the window leads to: in the accent color, and Return
    /// presses it. The App Store always asks before it takes money.
    @ViewBuilder func leading(_ leads: Bool) -> some View {
        if leads {
            buttonStyle(.borderedProminent).keyboardShortcut(.defaultAction)
        } else {
            self
        }
    }
}

struct LevelsView: View {
    @ObservedObject var store: Store
    let window: () -> NSWindow?

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            VStack(alignment: .leading, spacing: 4) {
                Text(headline).font(.title2.weight(.semibold))
                Text("Pro and Ultimate are bought once. There is no subscription.").foregroundStyle(.secondary)
            }
            if store.needsBase {
                Text("You own the upgrade. Pro features remain available. Buy Pro to use Ultimate again.")
                    .fixedSize(horizontal: false, vertical: true)
            }
            HStack(alignment: .top, spacing: 12) {
                ForEach(LevelText.all, id: \.level) { card($0) }
            }
            .fixedSize(horizontal: false, vertical: true)
            trial
            footer
        }
        .padding(20)
        .frame(width: 720)
    }

    /// The level that a file needs and that is not there yet.
    private var wanted: Level? { store.wanted.flatMap { store.level < $0 ? $0 : nil } }

    /// Decided in src/lib.rs. While the trial can start, Return starts it.
    private var lead: Int32 { arcforge_store_lead(store.level.rawValue, store.trialCanStart, wanted?.rawValue ?? -1) }

    private var headline: String { wanted == nil || store.reason.isEmpty ? "Choose what ArcForge can do" : store.reason }

    private func card(_ text: LevelText) -> some View {
        GroupBox {
            VStack(alignment: .leading, spacing: 10) {
                Text(text.name).font(.headline).accessibilityAddTraits(.isHeader)
                ForEach(text.points, id: \.self) { point in
                    Label { Text(point).fixedSize(horizontal: false, vertical: true) } icon: {
                        Image(systemName: "checkmark").foregroundStyle(.secondary).accessibilityHidden(true)
                    }
                    .font(.callout)
                }
                Spacer(minLength: 8)
                action(for: text)
            }
            .padding(8)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        }
        .overlay {
            if wanted == text.level {
                RoundedRectangle(cornerRadius: 10).strokeBorder(Color.accentColor, lineWidth: 2)
            }
        }
    }

    @ViewBuilder private func action(for text: LevelText) -> some View {
        if text.level == .free {
            Text("Free").foregroundStyle(.secondary).frame(height: 28)
        } else if store.needsBase && text.level == .pro {
            Text("Available").frame(height: 28)
        } else if store.owned >= text.level {
            Label("Bought", systemImage: "checkmark.circle.fill").foregroundStyle(.secondary).frame(height: 28)
        } else if let id = product(for: text.level), let price = store.price(id) {
            let upgrades = id == store.offer.upgrade
            let action = store.needsBase ? "Buy Pro for" : upgrades ? "Upgrade for" : "Buy for"
            let productName = store.needsBase ? "ArcForge Pro" : text.name
            Button {
                Task { await store.buy(id, in: window()) }
            } label: {
                Text("\(action) \(price)").frame(maxWidth: .infinity)
            }
            .controlSize(.large)
            .disabled(store.working != nil)
            .accessibilityLabel("\(upgrades ? "Upgrade to" : "Buy") \(productName) for \(price)")
            .leading(lead == text.level.rawValue)
        } else if store.prices == .loading {
            ProgressView().controlSize(.small).frame(height: 28).accessibilityLabel("Loading the price")
        } else {
            Text("No price at the moment").foregroundStyle(.secondary).frame(height: 28)
        }
    }

    /// Owners of Pro pay the difference for Ultimate.
    private func product(for level: Level) -> String? {
        switch level {
        case .free: nil
        case .pro: store.offer.pro
        case .ultimate: store.needsBase ? store.offer.pro : store.owned == .pro ? store.offer.upgrade : store.offer.ultimate
        }
    }

    /// Apple wants to see the length of the trial, what ends with it and what the
    /// full product costs, before it starts (guideline 3.1.1).
    @ViewBuilder private var trial: some View {
        if store.trialCanStart {
            GroupBox {
                HStack(alignment: .center, spacing: 16) {
                    Text(trialTerms)
                        .font(.callout)
                        .fixedSize(horizontal: false, vertical: true)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    Button("Start \(store.offer.trialDays)-day Trial") {
                        Task { await store.buy(store.offer.trial, in: window()) }
                    }
                    .controlSize(.large)
                    .disabled(store.working != nil)
                    .leading(lead == 0)
                }
                .padding(8)
            }
        } else if store.trialEnds != nil {
            Label("The trial runs until \(store.endOfTrial). Until then you have everything."
                + (store.owned == .pro ? " After that you keep ArcForge Pro." : ""), systemImage: "clock")
                .font(.callout)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private var trialTerms: String {
        let days = store.offer.trialDays
        let files = "Your archives and files stay as they are."
        if store.owned == .pro {
            let keep = store.price(store.needsBase ? store.offer.pro : store.offer.upgrade).map {
                store.needsBase ? "To keep Ultimate, buy Pro for \($0)." : "To keep Ultimate, upgrade for \($0)."
            } ?? ""
            return "Try everything in Ultimate for \(days) days, for free. After that you keep ArcForge Pro, and nothing "
                + "is charged by itself. \(keep) \(files)"
        }
        var keep = ""
        if let pro = store.price(store.offer.pro), let ultimate = store.price(store.offer.ultimate) {
            keep = "To keep the rest, buy Pro for \(pro) or Ultimate for \(ultimate)."
        }
        return "Try everything for \(days) days, for free. After that ArcForge goes back to its free part, and nothing is "
            + "charged by itself. \(keep) \(files)"
    }

    private var footer: some View {
        VStack(alignment: .leading, spacing: 10) {
            if let notice = store.notice {
                let symbol = notice == .alreadyRequested ? "info.circle"
                    : notice.isProblem ? "exclamationmark.triangle" : "checkmark.circle"
                Label(notice.text, systemImage: symbol)
                    .fixedSize(horizontal: false, vertical: true)
            } else if store.prices == .unavailable {
                HStack {
                    Label("The App Store did not answer. What you bought works without it. For the prices ArcForge needs "
                        + "a connection.", systemImage: "wifi.slash")
                        .fixedSize(horizontal: false, vertical: true)
                    Button("Try Again") { Task { await store.loadPrices() } }
                }
            }
            HStack {
                Button("Restore Purchases") { Task { await store.restore() } }.disabled(store.working != nil)
                if store.working != nil { ProgressView().controlSize(.small).accessibilityLabel("Waiting for the App Store") }
                Spacer()
                Link("Privacy Policy", destination: URL(string: "https://github.com/stokaro/arcforge/blob/main/appstore/privacy-policy.md")!)
            }
        }
    }
}
