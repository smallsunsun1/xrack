// Run with Swift on a dedicated macOS test login. Never switch input sources or start VoiceOver.
import AppKit
import ApplicationServices
import Foundation

struct ProbeError: Error, CustomStringConvertible {
    let description: String
    init(_ message: String) { description = message }
}

func attribute(_ node: AXUIElement, _ key: String, argument: AXValue? = nil) -> CFTypeRef? {
    var result: CFTypeRef?
    let status: AXError
    if let argument {
        status = AXUIElementCopyParameterizedAttributeValue(node, key as CFString, argument, &result)
    } else {
        status = AXUIElementCopyAttributeValue(node, key as CFString, &result)
    }
    return status == .success ? result : nil
}

func waitFor<T>(_ message: String, seconds: Double = 8, read: () throws -> T?) throws -> T {
    let deadline = ProcessInfo.processInfo.systemUptime + seconds
    repeat {
        if let value = try read() { return value }
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.075))
    } while ProcessInfo.processInfo.systemUptime < deadline
    throw ProbeError(message)
}

func text(_ node: AXUIElement) -> String? { attribute(node, "AXValue") as? String }

func editor(in root: AXUIElement, startingWith heading: String) -> AXUIElement? {
    var pending = [root]
    var visited = 0
    while let node = pending.popLast(), visited < 512 {
        visited += 1
        let role = attribute(node, "AXRole") as? String
        if (role == "AXTextArea" || role == "AXTextField"),
           text(node)?.hasPrefix(heading) == true { return node }
        if let children = attribute(node, "AXChildren") as? [AXUIElement] {
            pending.append(contentsOf: children)
        }
    }
    return nil
}

func range(_ length: Int) throws -> AXValue {
    var location = CFRange(location: 0, length: length)
    guard let value = AXValueCreate(.cfRange, &location) else { throw ProbeError("Invalid text range") }
    return value
}

func change(_ node: AXUIElement, _ key: String, _ value: CFTypeRef) throws {
    let status = AXUIElementSetAttributeValue(node, key as CFString, value)
    guard status == .success else { throw ProbeError("Failed to set \(key) (\(status.rawValue))") }
}

func checkRange(_ field: AXUIElement, heading: String) throws {
    let selection = try range(heading.utf16.count)
    let line = attribute(field, "AXStringForRange", argument: selection) as? String
    guard line == heading, let value = attribute(field, "AXBoundsForRange", argument: selection),
          CFGetTypeID(value) == AXValueGetTypeID() else { throw ProbeError("Missing heading text or range") }
    var box = CGRect.zero
    guard AXValueGetValue(value as! AXValue, .cgRect, &box), !box.isEmpty,
          box.minX.isFinite, box.minY.isFinite else { throw ProbeError("Invalid heading bounds") }
    try change(field, "AXSelectedTextRange", selection)
    let _: Bool = try waitFor("Selection did not reach the document") {
        let selected = attribute(field, "AXSelectedText") as? String
        return selected == heading ? true : nil
    }
}

func checkFrontmost(_ pid: pid_t) throws {
    guard NSWorkspace.shared.frontmostApplication?.processIdentifier == pid else {
        throw ProbeError("The test window lost focus")
    }
}

// Compare known phrases only. Do not store or print the user's speech history.
func readHeading(_ field: AXUIElement, pid: pid_t, heading: String) throws {
    guard NSWorkspace.shared.isVoiceOverEnabled,
          let query = NSAppleScript(source: "tell application \"VoiceOver\" to return content of last phrase")
    else { throw ProbeError("Start VoiceOver on the test account before --voiceover") }
    try checkFrontmost(pid)
    try change(field, "AXSelectedTextRange", range(0))
    let _: Bool = try waitFor("Cannot collapse the selection") {
        (attribute(field, "AXSelectedText") as? String) == "" ? true : nil
    }
    let target = String(heading.prefix(heading.hasPrefix("First") ? 11 : 4))
    func announced() throws -> Bool {
        try checkFrontmost(pid)
        guard NSWorkspace.shared.isVoiceOverEnabled else { throw ProbeError("VoiceOver stopped") }
        var error: NSDictionary?
        let spoken = query.executeAndReturnError(&error).stringValue ?? ""
        if error != nil { throw ProbeError("Enable VoiceOver scripting for the test account") }
        return spoken.localizedCaseInsensitiveContains(target)
    }
    let _: Bool = try waitFor("VoiceOver still reports the previous selection") {
        try announced() ? nil : true
    }
    try change(field, "AXSelectedTextRange", range(heading.utf16.count))
    let _: Bool = try waitFor("VoiceOver did not announce the selected heading", seconds: 15) {
        try announced() ? true : nil
    }
    print("Passed VoiceOver heading announcement.")
}

func checkPinyin(_ field: AXUIElement, pid: pid_t) throws {
    try checkFrontmost(pid)
    try change(field, "AXSelectedTextRange", range(0))
    let _: Bool = try waitFor("Cannot place the insertion point") {
        (attribute(field, "AXSelectedText") as? String) == "" ? true : nil
    }
    guard let original = text(field) else { throw ProbeError("No editor value") }
    // n i h a o followed by the first candidate. Send only to this child.
    let keys: [CGKeyCode] = [45, 34, 4, 0, 31, 49]
    for key in keys {
        for down in [true, false] {
            try checkFrontmost(pid)
            guard (attribute(field, "AXFocused") as? Bool) == true,
                  let event = CGEvent(keyboardEventSource: nil, virtualKey: key, keyDown: down)
            else { throw ProbeError("Cannot address the test editor") }
            event.flags = []
            event.postToPid(pid)
            RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.08))
        }
        if key != 49 && text(field) != original {
            throw ProbeError("The Pinyin preedit changed the committed document")
        }
    }
    let _: Bool = try waitFor("The Pinyin IME did not commit 你好 as a single replacement") {
        text(field) == "你好" + original ? true : nil
    }
    print("Passed Pinyin marked text isolation and commit.")
}

func run() throws {
    let options = Array(CommandLine.arguments.dropFirst())
    let flags = Set(options.dropFirst())
    guard let path = options.first, !path.hasPrefix("--"),
          flags.isSubset(of: ["--zh", "--pinyin", "--voiceover"]) else {
        throw ProbeError("Usage: swift check-macos.swift /path/to/document-editor [--zh] [--pinyin] [--voiceover]")
    }
    guard AXIsProcessTrusted() else { throw ProbeError("Run on an Accessibility-enabled test host") }
    let app = Process()
    app.executableURL = URL(fileURLWithPath: path)
    let zh = flags.contains("--zh")
    app.arguments = ["--locale", zh ? "zh-CN" : "en-US", "--rich-demo"]
    try app.run()
    defer { if app.isRunning { app.terminate() } }
    let pid = app.processIdentifier
    let root = AXUIElementCreateApplication(pid)
    let heading = zh ? "沿着运河，寻找第一束光" : "First light on the canal"
    let field: AXUIElement = try waitFor("Missing accessible rich editor", seconds: 35) {
        guard app.isRunning else { throw ProbeError("Draft exited early") }
        return editor(in: root, startingWith: heading)
    }
    try change(field, "AXFocused", kCFBooleanTrue)
    let _: Bool = try waitFor("The editor did not receive accessibility focus") {
        (attribute(field, "AXFocused") as? Bool) == true ? true : nil
    }
    try checkRange(field, heading: heading)
    print("Passed macOS editor, UTF-16 range, selection and screen bounds.")
    if flags.contains("--voiceover") { try readHeading(field, pid: pid, heading: heading) }
    if flags.contains("--pinyin") { try checkPinyin(field, pid: pid) }
}

do {
    try run()
} catch {
    FileHandle.standardError.write(Data("\(error)\n".utf8))
    exit(1)
}
