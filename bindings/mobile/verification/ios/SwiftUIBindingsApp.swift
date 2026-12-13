import ConsumerUI
import SwiftUI
import XRackMobile

@MainActor
private final class Card {
    let page: XRackUI.BindingCard
    let count: XRackMutableProperty<Int64>
    let doubled: XRackProperty<Int64>
    let starred: XRackMutableProperty<Bool>

    init() throws {
        guard let module = UIResources.module, let metadata = UIResources.interface else {
            throw CocoaError(.fileNoSuchFile)
        }
        let page = try XRackUI.BindingCard(module: module, interface: metadata)
        self.page = page
        count = try page.bindCount()
        doubled = try page.bindDoubled()
        starred = try page.globalFavorites().bindStarred()
    }
}

@MainActor
private struct CardControls: View {
    let page: XRackUI.BindingCard
    @ObservedObject var count: XRackMutableProperty<Int64>
    @ObservedObject var doubled: XRackProperty<Int64>
    @ObservedObject var starred: XRackMutableProperty<Bool>

    var body: some View {
        Text("Native \(count.value) · " + (starred.value ? "Starred" : "Regular"))
        Text("Derived \(doubled.value)")
        Button("Native increment") { count.binding.wrappedValue += 1 }
        Toggle("Native favorite", isOn: starred.binding)
        Button("Revert write") {
            let old = count.value
            count.binding.wrappedValue = old + 10
            precondition(count.value == old + 10)
            do { try page.setCount(old) }
            catch { preconditionFailure(error.localizedDescription) }
        }
    }
}

@MainActor
private struct BindingDemo: View {
    @State private var card: Card?
    @State private var error: String?

    private func replace() {
        do { card = try Card() }
        catch { self.error = error.localizedDescription }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("SwiftUI / XRack").font(.title2.bold())
            if let error { Text(error) }
            if let card {
                CardControls(page: card.page, count: card.count, doubled: card.doubled, starred: card.starred)
                Button("Replace component") { replace() }
                XRackContent(card.page.component).frame(height: 200)
            }
            Spacer()
        }
        .padding(20)
        .onAppear { if card == nil { replace() } }
    }
}

@main
struct ConsumerApp: App {
    var body: some Scene { WindowGroup { BindingDemo() } }
}
