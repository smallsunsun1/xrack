import Contacts
import ContactsUI
import UIKit

/// Presents Apple's contact picker for a property chosen by the user.
@MainActor public enum XRackContactPicker {
    public enum Field: Sendable {
        case phone
        case email

        fileprivate var key: String {
            switch self {
            case .phone: CNContactPhoneNumbersKey
            case .email: CNContactEmailAddressesKey
            }
        }
    }

    public struct Selection: Equatable, Sendable {
        public let name: String
        public let value: String
    }

    /// Returns nil when the picker is dismissed without a selection.
    public static func pick(_ field: Field, from presenter: UIViewController) async throws -> Selection? {
        try Task.checkCancellation()
        guard presenter.viewIfLoaded?.window != nil, presenter.presentedViewController == nil,
              !presenter.isBeingPresented, !presenter.isBeingDismissed else {
            throw XRackError(message: "The contact picker requires a visible, idle view controller.")
        }
        return try await ContactPickerRequest(field).pick(from: presenter)
    }
}

// ContactsUI delivers the view controller's delegate callbacks on the UIKit main thread.
@MainActor private final class ContactPickerRequest: NSObject, @preconcurrency CNContactPickerDelegate {
    private let picker = CNContactPickerViewController()
    private let field: XRackContactPicker.Field
    private var continuation: CheckedContinuation<XRackContactPicker.Selection?, any Error>?

    init(_ field: XRackContactPicker.Field) {
        self.field = field
        super.init()
        picker.delegate = self
        picker.displayedPropertyKeys = [field.key]
        picker.predicateForEnablingContact = NSPredicate(format: "%K.@count > 0", field.key)
        picker.predicateForSelectionOfContact = NSPredicate(value: false)
        picker.predicateForSelectionOfProperty = NSPredicate(format: "key == %@", field.key)
        picker.modalPresentationStyle = .fullScreen
    }

    func pick(from presenter: UIViewController) async throws -> XRackContactPicker.Selection? {
        try await withTaskCancellationHandler {
            try Task.checkCancellation()
            return try await withCheckedThrowingContinuation { continuation in
                self.continuation = continuation
                presenter.present(picker, animated: true)
            }
        } onCancel: {
            Task { @MainActor in self.finish(.failure(CancellationError())) }
        }
    }

    func contactPickerDidCancel(_ picker: CNContactPickerViewController) {
        finish(.success(nil))
    }

    func contactPicker(_ picker: CNContactPickerViewController, didSelect property: CNContactProperty) {
        guard property.key == field.key else {
            finish(.failure(XRackError(message: "The contact picker returned a different property.")))
            return
        }
        let value: String?
        switch field {
        case .phone: value = (property.value as? CNPhoneNumber)?.stringValue
        case .email: value = property.value as? String
        }
        guard let value, !value.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            finish(.failure(XRackError(message: "The selected contact did not provide the requested property.")))
            return
        }
        let contact = property.contact
        let descriptor = CNContactFormatter.descriptorForRequiredKeys(for: .fullName)
        let formatted = contact.areKeysAvailable([descriptor])
            ? CNContactFormatter.string(from: contact, style: .fullName)
            : nil
        let name = formatted ?? [
            contact.isKeyAvailable(CNContactGivenNameKey) ? contact.givenName : "",
            contact.isKeyAvailable(CNContactFamilyNameKey) ? contact.familyName : "",
        ].filter { !$0.isEmpty }.joined(separator: " ")
        finish(.success(.init(name: name, value: value)))
    }

    private func finish(_ result: Result<XRackContactPicker.Selection?, any Error>) {
        guard let continuation else { return }
        self.continuation = nil
        if picker.presentingViewController != nil {
            if picker.isBeingDismissed,
               picker.transitionCoordinator?.animate(alongsideTransition: nil, completion: { _ in
                   continuation.resume(with: result)
               }) == true {
                return
            }
            picker.dismiss(animated: true) { continuation.resume(with: result) }
        } else {
            continuation.resume(with: result)
        }
    }
}
