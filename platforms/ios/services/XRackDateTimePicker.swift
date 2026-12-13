import UIKit
import XRackMobileCore

/// Presents UIKit date and time controls and returns their civil fields.
@MainActor public enum XRackDateTimePicker {
    public static func pickDate(
        from presenter: UIViewController, initial: DateComponents,
        minimum: DateComponents = DateComponents(year: 1, month: 1, day: 1),
        maximum: DateComponents = DateComponents(year: 9999, month: 12, day: 31)
    ) async throws -> DateComponents? {
        try await present(
            from: presenter, mode: 0, initial: dateCode(initial),
            minimum: dateCode(minimum), maximum: dateCode(maximum)
        ).map { value in
            DateComponents(year: Int(value / 10000), month: Int(value / 100 % 100), day: Int(value % 100))
        }
    }

    /// The user chooses hours and minutes. The initial seconds are retained.
    public static func pickTime(
        from presenter: UIViewController, initial: DateComponents,
        minimum: DateComponents = DateComponents(hour: 0, minute: 0, second: 0),
        maximum: DateComponents = DateComponents(hour: 23, minute: 59, second: 59)
    ) async throws -> DateComponents? {
        try await present(
            from: presenter, mode: 1, initial: seconds(initial),
            minimum: seconds(minimum), maximum: seconds(maximum)
        ).map { value in
            DateComponents(hour: Int(value / 3600), minute: Int(value / 60 % 60), second: Int(value % 60))
        }
    }

    private static func dateCode(_ date: DateComponents) throws -> Int32 {
        guard let year = date.year, (1...9999).contains(year),
              let month = date.month, (1...12).contains(month),
              let day = date.day, (1...31).contains(day) else {
            throw XRackError(message: "Provide a valid Gregorian date.")
        }
        return Int32(year * 10000 + month * 100 + day)
    }

    private static func seconds(_ time: DateComponents) throws -> Int32 {
        guard let hour = time.hour, (0...23).contains(hour),
              let minute = time.minute, (0...59).contains(minute),
              (0...59).contains(time.second ?? 0), (time.nanosecond ?? 0) == 0 else {
            throw XRackError(message: "Provide a valid time of day in whole seconds.")
        }
        return Int32(hour * 3600 + minute * 60 + (time.second ?? 0))
    }

    private static func present(
        from presenter: UIViewController, mode: Int32, initial: Int32, minimum: Int32, maximum: Int32
    ) async throws -> Int32? {
        try Task.checkCancellation()
        guard minimum <= initial, initial <= maximum else {
            throw XRackError(message: "The initial value must be within the picker range.")
        }
        guard presenter.viewIfLoaded?.window != nil, presenter.presentedViewController == nil,
              !presenter.isBeingPresented, !presenter.isBeingDismissed else {
            throw XRackError(message: "The date and time picker requires a visible, idle view controller.")
        }
        return try await DateTimePickerRequest().present(
            from: presenter, mode: mode, initial: initial, minimum: minimum, maximum: maximum
        )
    }
}

@MainActor private final class DateTimePickerRequest {
    private var controller: UIViewController?
    private var completion: CheckedContinuation<Int32?, any Error>?

    func present(
        from presenter: UIViewController, mode: Int32, initial: Int32, minimum: Int32, maximum: Int32
    ) async throws -> Int32? {
        try await withTaskCancellationHandler {
            try Task.checkCancellation()
            return try await withCheckedThrowingContinuation { reply in
                guard let picker = xrack_ios_date_time_picker_create(mode, initial, minimum, maximum, { [weak self] value in
                    self?.finish(.success(value < 0 ? nil : value))
                }) else {
                    reply.resume(throwing: XRackError(message: "The system calendar could not represent the picker values."))
                    return
                }
                completion = reply
                controller = picker
                presenter.present(picker, animated: true)
            }
        } onCancel: {
            Task { @MainActor in self.finish(.failure(CancellationError())) }
        }
    }

    private func finish(_ result: Result<Int32?, any Error>) {
        guard let reply = completion else { return }
        completion = nil
        let picker = controller
        controller = nil
        if let picker, picker.presentingViewController != nil, !picker.isBeingDismissed {
            picker.dismiss(animated: true) { reply.resume(with: result) }
        } else {
            reply.resume(with: result)
        }
    }
}
