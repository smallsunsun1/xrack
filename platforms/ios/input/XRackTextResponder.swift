import UIKit

enum HardwarePressPhase {
    case began
    case ended
    case cancelled
}

@MainActor
func hardwareKeyName(_ key: UIKey) -> String? {
    switch key.keyCode {
    case .keyboardLeftArrow: "ArrowLeft"
    case .keyboardRightArrow: "ArrowRight"
    case .keyboardUpArrow: "ArrowUp"
    case .keyboardDownArrow: "ArrowDown"
    case .keyboardReturnOrEnter, .keyboardReturn, .keypadEnter: "Enter"
    case .keyboardSpacebar: " "
    case .keyboardTab: "Tab"
    case .keyboardEscape: "Escape"
    case .keyboardDeleteOrBackspace: "Backspace"
    case .keyboardDeleteForward: "Delete"
    case .keyboardHome: "Home"
    case .keyboardEnd: "End"
    case .keyboardPageUp: "PageUp"
    case .keyboardPageDown: "PageDown"
    case .keyboardInsert: "Insert"
    case .keyboardApplication: "ContextMenu"
    case .keyboardLeftShift, .keyboardRightShift: "Shift"
    case .keyboardLeftControl, .keyboardRightControl: "Control"
    case .keyboardLeftAlt, .keyboardRightAlt: "Alt"
    case .keyboardLeftGUI, .keyboardRightGUI: "Meta"
    default:
        if (UIKeyboardHIDUsage.keyboardF1.rawValue...UIKeyboardHIDUsage.keyboardF12.rawValue).contains(key.keyCode.rawValue) {
            "F\(key.keyCode.rawValue - UIKeyboardHIDUsage.keyboardF1.rawValue + 1)"
        } else {
            printableHardwareText(key.charactersIgnoringModifiers)
        }
    }
}

func printableHardwareText(_ value: String) -> String? {
    guard !value.isEmpty,
          value.unicodeScalars.allSatisfy({ $0.properties.generalCategory != .control &&
            $0.properties.generalCategory != .privateUse }) else { return nil }
    return value
}

@MainActor
final class XRackTextResponder: UITextView, UITextViewDelegate {
    struct State: Equatable {
        let session: UInt64
        let text: String
        let selection: NSRange
        let keyboard: UInt8
        let multiline: Bool
        let returnKey: UInt8
        let fieldNavigation: UInt8
        let purpose: UInt8
        let assistance: UInt8

        var keyType: UIReturnKeyType {
            switch returnKey {
                case 1: .next
                case 2: .done
                case 3: .go
                case 4: .send
                case 5: .search
                case 6: .default
                default: keyboard == 4 ? .search : .default
            }
        }

        // UIKit has no Previous return key. Number and phone pads have no return key at all.
        var submitTitle: String? {
            if returnKey == 6 { return "Previous" }
            guard keyboard == 2 || keyboard == 3 || keyboard == 7 else { return nil }
            switch keyType {
                case .next: return "Next"
                case .go: return "Go"
                case .send: return "Send"
                case .search: return "Search"
                default: return "Done"
            }
        }

        var capitalization: UITextAutocapitalizationType {
            switch assistance & 3 {
                case 1: .words
                case 2: .sentences
                case 3: .allCharacters
                default: .none
            }
        }

        var correction: UITextAutocorrectionType {
            switch (assistance >> 2) & 3 {
                case 1: .no
                case 2: .yes
                default: .default
            }
        }

        var spelling: UITextSpellCheckingType {
            switch (assistance >> 4) & 3 {
                case 1: .no
                case 2: .yes
                default: .default
            }
        }

        var contentType: UITextContentType? {
            switch purpose {
                case 1: .username
                case 2: .password
                case 3: .newPassword
                case 4: .oneTimeCode
                case 5: .emailAddress
                case 6: .telephoneNumber
                case 7: .name
                case 8: .givenName
                case 9: .middleName
                case 10: .familyName
                case 11: .fullStreetAddress
                case 12: .streetAddressLine1
                case 13: .streetAddressLine2
                case 14: .addressCity
                case 15: .addressState
                case 16: .postalCode
                case 17: .countryName
                case 18: .sublocality
                default:
                    switch keyboard {
                        case 5: .emailAddress
                        case 6: .URL
                        case 7: .telephoneNumber
                        default: nil
                    }
            }
        }
    }

    enum Action: UInt32 {
        case submit = 0
        case previousField = 1
        case nextField = 2
    }

    var onEdit: ((State, String, NSRange, NSRange?) -> (accepted: Bool, state: State?)?)?
    var onAction: ((UInt64, Action) -> Void)?
    var onHardwarePress: ((UIPress, HardwarePressPhase) -> Bool)?
    private var state: State?
    private var synchronizing = false
    private var inputDepth = 0
    private var pendingNativeEdit: DispatchWorkItem?
    private var engineSelectionSession: UInt64?
    private var installedReturnKey: UInt8?
    private var installedNavigation: UInt8?
    private var scrollDismissedSession: UInt64?
    private lazy var keyboardToolbar = UIToolbar()
    private lazy var previousField = editorButton("Previous field", action: .previousField)
    private lazy var nextField = editorButton("Next field", action: .nextField)
    private struct MarkedInput {
        let value: String
        let selection: NSRange
        let clearedValue: String
        let start: Int
    }
    private var markedInput: MarkedInput?

    init() {
        super.init(frame: .zero, textContainer: nil)
        delegate = self
        isAccessibilityElement = false
        accessibilityElementsHidden = true
        alpha = 0.02
        backgroundColor = .clear
        textColor = .clear
        tintColor = .clear
        textContainerInset = .zero
        isScrollEnabled = false
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? { nil }

    // UIKit can end a composition if the backing UITextView moves. Translate
    // the rendered insertion point for candidate queries without moving it.
    private var renderedCaret: CGRect?

    func placeInsertion(_ caret: CGRect?) {
        renderedCaret = caret
        if let caret, !hasMarkedInput, frame != caret { frame = caret }
    }

    private var localInsertion: CGRect? {
        guard let renderedCaret, let superview, isFirstResponder, !synchronizing else { return nil }
        return convert(renderedCaret, from: superview)
    }

    override func caretRect(for position: UITextPosition) -> CGRect {
        if let localInsertion, let selection = selectedTextRange,
           offset(from: position, to: selection.end) == 0 {
            return localInsertion
        }
        return super.caretRect(for: position)
    }

    override func firstRect(for range: UITextRange) -> CGRect {
        if let localInsertion {
            if range.isEmpty, let selection = selectedTextRange, offset(from: range.start, to: selection.end) == 0 {
                return localInsertion
            }
            if let marked = markedTextRange, offset(from: range.start, to: marked.start) == 0,
               offset(from: range.end, to: marked.end) == 0 {
                return localInsertion
            }
        }
        return super.firstRect(for: range)
    }

    func keepSelectionInScene(session: UInt64) { engineSelectionSession = session }

    private var engineOwnsSelection: Bool {
        engineSelectionSession != nil && engineSelectionSession == state?.session
    }

    private func nativeSelection(_ selection: NSRange) -> NSRange {
        engineOwnsSelection ? NSRange(location: NSMaxRange(selection), length: 0) : selection
    }

    var hasMarkedInput: Bool {
        markedTextRange != nil || text.map { isClearedMarkedBuffer($0, selectedRange) } == true
    }

    func dismissKeyboardForScroll() -> Bool {
        guard let session = state?.session, isFirstResponder, !hasMarkedInput else { return false }
        if pendingNativeEdit != nil { publish() }
        guard state?.session == session, !hasMarkedInput else { return false }
        scrollDismissedSession = session
        guard resignFirstResponder() else {
            scrollDismissedSession = nil
            return false
        }
        return true
    }

    func showKeyboardAfterScroll() {
        guard let session = state?.session, session == scrollDismissedSession else { return }
        scrollDismissedSession = nil
        becomeFirstResponder()
    }

    private func isClearedMarkedBuffer(_ value: String, _ selection: NSRange) -> Bool {
        guard let markedInput else { return false }
        return selection == NSRange(location: markedInput.start, length: 0)
            && value == markedInput.clearedValue
    }

    func sync(_ next: State?, discardMarked: Bool = false) {
        let previous = state
        if pendingNativeEdit != nil && previous == next && !discardMarked { return }
        discardPendingNativeEdit()
        state = next
        if scrollDismissedSession != next?.session { scrollDismissedSession = nil }
        synchronizing = true
        defer { synchronizing = false }
        guard let next else {
            renderedCaret = nil
            markedInput = nil
            engineSelectionSession = nil
            if markedTextRange != nil { unmarkText() }
            if isFirstResponder { resignFirstResponder() }
            installedReturnKey = nil
            installedNavigation = nil
            textContentType = nil
            if !text.isEmpty { text = "" }
            return
        }
        if engineSelectionSession != next.session { engineSelectionSession = nil }
        let changed = previous?.session != next.session
        if !changed && !discardMarked && previous?.text == next.text
            && previous?.selection == next.selection
            && hasMarkedInput { return }
        markedInput = nil
        if markedTextRange != nil { unmarkText() }
        if changed {
            isSecureTextEntry = next.keyboard == 1
            keyboardType = switch next.keyboard {
                case 2: .numbersAndPunctuation
                case 3: .decimalPad
                case 5: .emailAddress
                case 6: .URL
                case 7: .phonePad
                default: .default
            }
        }
        let contentChanged = textContentType != next.contentType
        if contentChanged { textContentType = next.contentType }
        let assistanceChanged = autocapitalizationType != next.capitalization
            || autocorrectionType != next.correction || spellCheckingType != next.spelling
        if assistanceChanged {
            autocapitalizationType = next.capitalization
            autocorrectionType = next.correction
            spellCheckingType = next.spelling
        }
        let traitsChanged = installedReturnKey != next.returnKey || installedNavigation != next.fieldNavigation
        if changed || traitsChanged { applyKeyboardActions(next) }
        if text != next.text { text = next.text }
        let selection = nativeSelection(next.selection)
        if selectedRange != selection { selectedRange = selection }
        if changed || traitsChanged || contentChanged || assistanceChanged {
            if isFirstResponder {
                reloadInputViews()
            } else if scrollDismissedSession != next.session {
                becomeFirstResponder()
            }
        }
    }

    private func editorButton(_ title: String, action: Action) -> UIBarButtonItem {
        let localizedTitle = NSLocalizedString(title, comment: "XRack keyboard action")
        return UIBarButtonItem(title: localizedTitle, primaryAction: UIAction { [weak self] _ in
            self?.performEditorAction(action)
        })
    }

    private func applyKeyboardActions(_ state: State) {
        installedReturnKey = state.returnKey
        installedNavigation = state.fieldNavigation
        returnKeyType = state.keyType
        let showNavigation = state.fieldNavigation & 4 != 0
        guard showNavigation || state.submitTitle != nil else {
            inputAccessoryView = nil
            return
        }
        var items: [UIBarButtonItem] = []
        if showNavigation {
            previousField.isEnabled = state.fieldNavigation & 1 != 0
            nextField.isEnabled = state.fieldNavigation & 2 != 0
            if state.returnKey != 6 { items.append(previousField) }
            if state.submitTitle == nil || state.keyType != .next { items.append(nextField) }
        }
        if let title = state.submitTitle {
            items.append(.flexibleSpace())
            items.append(editorButton(title, action: .submit))
        }
        keyboardToolbar.items = items
        keyboardToolbar.sizeToFit()
        inputAccessoryView = keyboardToolbar
    }

    private func performEditorAction(_ action: Action) {
        guard let session = state?.session, !hasMarkedInput else { return }
        if pendingNativeEdit != nil { publish() }
        guard state?.session == session else { return }
        onAction?(session, action)
    }

    override func setMarkedText(_ markedText: String?, selectedRange: NSRange) {
        withEditorSelection { super.setMarkedText(markedText, selectedRange: selectedRange) }
    }

    override func unmarkText() {
        let candidate = !synchronizing && inputDepth == 0 && hasMarkedInput ? markedInput : nil
        inputDepth += 1
        super.unmarkText()
        if let candidate, markedTextRange == nil, let text, isClearedMarkedBuffer(text, selectedRange) {
            // A commit can arrive while UIKit temporarily holds the buffer with the old marked span removed.
            self.text = candidate.value
            selectedRange = candidate.selection
        }
        inputDepth -= 1
        publish()
    }

    override func insertText(_ text: String) {
        withEditorSelection { super.insertText(text) }
    }

    override func deleteBackward() {
        withEditorSelection { super.deleteBackward() }
    }

    override func copy(_ sender: Any?) { withEditorSelection { super.copy(sender) } }
    override func cut(_ sender: Any?) { withEditorSelection { super.cut(sender) } }
    override func paste(_ sender: Any?) { withEditorSelection { super.paste(sender) } }

    override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
        if engineOwnsSelection, let state, state.selection.length > 0, state.keyboard != 1,
           action == #selector(copy(_:)) || action == #selector(cut(_:)) { return true }
        return super.canPerformAction(action, withSender: sender)
    }

    private func withEditorSelection(_ action: () -> Void) {
        inputDepth += 1
        let keptSession = engineSelectionSession
        let selection = engineOwnsSelection && markedTextRange == nil && (state?.selection.length ?? 0) > 0
            ? state?.selection : nil
        if let selection {
            // The hidden editor supplies keyboard input. XRack's scene alone owns the touch handles.
            engineSelectionSession = nil
            selectedRange = selection
        }
        action()
        if let selection, let state, text == state.text, markedTextRange == nil, selectedRange == selection {
            engineSelectionSession = keptSession
            selectedRange = nativeSelection(selection)
        }
        inputDepth -= 1
        publish()
    }

    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        let remaining = presses.filter { press in
            guard !hasMarkedInput, let key = press.key else { return true }
            let flags = key.modifierFlags
            switch hardwareKeyName(key) {
            case "Tab", "Escape", "ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown",
                 "Home", "End", "PageUp", "PageDown", "Enter", "ContextMenu":
                return onHardwarePress?(press, .began) != true
            default:
                guard !flags.isDisjoint(with: [.command, .control]) ||
                      (UIKeyboardHIDUsage.keyboardF1.rawValue...UIKeyboardHIDUsage.keyboardF12.rawValue).contains(key.keyCode.rawValue)
                else { return true }
                return onHardwarePress?(press, .began) != true
            }
        }
        if !remaining.isEmpty { super.pressesBegan(remaining, with: event) }
    }

    override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        let remaining = presses.filter { onHardwarePress?($0, .ended) != true }
        if !remaining.isEmpty { super.pressesEnded(remaining, with: event) }
    }

    override func pressesCancelled(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        let remaining = presses.filter { onHardwarePress?($0, .cancelled) != true }
        if !remaining.isEmpty { super.pressesCancelled(remaining, with: event) }
    }

    func textViewDidChange(_ textView: UITextView) { enqueueNativeEdit() }
    func textViewDidChangeSelection(_ textView: UITextView) { enqueueNativeEdit() }

    func textView(_ textView: UITextView, shouldChangeTextIn range: NSRange,
                  replacementText text: String) -> Bool {
        guard text == "\n", state?.multiline == false, markedTextRange == nil else { return true }
        performEditorAction(.submit)
        return false
    }

    private func enqueueNativeEdit() {
        guard !synchronizing, scrollDismissedSession == nil, inputDepth == 0, pendingNativeEdit == nil else { return }
        // UIKit can notify its selection delegate after removing a marked range and before installing its replacement.
        let edit = DispatchWorkItem { [weak self] in
            self?.pendingNativeEdit = nil
            self?.publish(fromDelegate: true)
        }
        pendingNativeEdit = edit
        DispatchQueue.main.async(execute: edit)
    }

    private func discardPendingNativeEdit() {
        pendingNativeEdit?.cancel()
        pendingNativeEdit = nil
    }

    private func publish(fromDelegate: Bool = false) {
        guard !synchronizing, inputDepth == 0, let state, let text else { return }
        discardPendingNativeEdit()
        let selection = selectedRange
        let marked = markedTextRange.map {
            NSRange(location: offset(from: beginningOfDocument, to: $0.start),
                    length: offset(from: $0.start, to: $0.end))
        }
        // Some IMEs briefly delete the old marked span before installing the next candidate.
        // An explicit UIKit input operation can still commit or delete it.
        if fromDelegate && marked == nil && isClearedMarkedBuffer(text, selection) { return }
        guard marked != nil || markedInput != nil || text != state.text
            || selection != nativeSelection(state.selection) else { return }
        guard let result = onEdit?(state, text, selection, marked) else { return }
        if let marked, result.accepted, result.state?.session == state.session {
            markedInput = MarkedInput(
                value: text, selection: selection,
                clearedValue: (text as NSString).replacingCharacters(in: marked, with: ""),
                start: marked.location)
            self.state = result.state
        } else {
            markedInput = nil
            sync(result.state, discardMarked: !result.accepted)
        }
    }
}
