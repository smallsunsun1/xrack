import UIKit
import XRackShareInbox

@MainActor
final class ShareInboxExtension: UIViewController {
    private let save = UIButton(type: .system)
    private let status = UILabel()
    private var importTask: Task<Void, Never>?

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .systemBackground
        status.text = "Save the shared content and open XRack Share Inbox to import it."
        status.numberOfLines = 0
        save.setTitle("Save to inbox", for: .normal)
        save.addAction(UIAction { [weak self] _ in self?.saveShare() }, for: .touchUpInside)
        let cancel = UIButton(type: .system)
        cancel.setTitle("Cancel", for: .normal)
        cancel.addAction(UIAction { [weak self] _ in
            self?.importTask?.cancel()
            self?.extensionContext?.cancelRequest(withError: CancellationError())
        }, for: .touchUpInside)
        let stack = UIStackView(arrangedSubviews: [status, save, cancel])
        stack.axis = .vertical
        stack.spacing = 16
        stack.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(stack)
        let safe = view.safeAreaLayoutGuide
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: safe.leadingAnchor, constant: 24),
            stack.trailingAnchor.constraint(equalTo: safe.trailingAnchor, constant: -24),
            stack.centerYAnchor.constraint(equalTo: safe.centerYAnchor),
        ])
    }

    private func saveShare() {
        guard importTask == nil, let context = extensionContext,
              let group = Bundle.main.object(forInfoDictionaryKey: "XRackShareInboxGroup") as? String
        else { return }
        save.isEnabled = false
        importTask = Task { @MainActor [weak self] in
            defer { self?.importTask = nil }
            do {
                let inbox = try XRackShareInbox(appGroup: group)
                try await inbox.accept(context.inputItems.compactMap { $0 as? NSExtensionItem })
                context.completeRequest(returningItems: nil)
            } catch is CancellationError {
                return
            } catch {
                self?.status.text = error.localizedDescription
                self?.save.isEnabled = true
            }
        }
    }
}
