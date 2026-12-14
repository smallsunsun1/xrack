import Foundation

@main
struct ShareInboxProbe {
    @MainActor
    static func main() async throws {
        let filesystem = FileManager.default
        let container = filesystem.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try filesystem.createDirectory(at: container, withIntermediateDirectories: false)
        defer { try? filesystem.removeItem(at: container) }
        let inbox = XRackShareInbox(container: container)

        let attachments = try ["First attachment", "Second attachment"].enumerated().map { index, text in
            let folder = container.appendingPathComponent("source\(index)")
            try filesystem.createDirectory(at: folder, withIntermediateDirectories: false)
            let url = folder.appendingPathComponent("笔记.txt")
            try text.write(to: url, atomically: true, encoding: .utf8)
            // Supply a temporary file representation rather than a persistent source path.
            let provider = NSItemProvider(contentsOf: url)
            provider?.suggestedName = "笔记.txt"
            return provider
        }
        let shared = NSExtensionItem()
        shared.attachments = [
            NSItemProvider(object: "共享文本" as NSString),
            NSItemProvider(object: URL(string: "https://example.org")! as NSURL),
        ] + attachments.compactMap { $0 }
        precondition(shared.attachments?.count == 4)
        let id = try await inbox.accept([shared], maxTotalBytes: 4096)

        let reopened = XRackShareInbox(container: container)
        let deliveries = try reopened.pending()
        precondition(deliveries.count == 1)
        let delivery = deliveries[0]
        precondition(delivery.id == id)
        precondition(delivery.text == "共享文本\nhttps://example.org")
        let importedFiles = try delivery.files.map { try String(contentsOf: $0, encoding: .utf8) }
        precondition(importedFiles == ["First attachment", "Second attachment"])
        precondition(delivery.files.allSatisfy { $0.lastPathComponent == "笔记.txt" })

        do {
            try await reopened.accept([shared], maxTotalBytes: 1)
            preconditionFailure("An oversized share was accepted")
        } catch XRackShareInbox.Error.byteLimit {}
        let afterFailure = try reopened.pending()
        precondition(afterFailure.map(\.id) == [id])

        try reopened.acknowledge(id)
        try reopened.acknowledge(id)
        let afterAck = try reopened.pending()
        precondition(afterAck.isEmpty)
        print("PASS iOS share inbox: text, URL, duplicate file names, byte limit, durable read and acknowledgment")
    }
}
