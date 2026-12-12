import UIKit
import XRackMobileCore

/// A draft whose details can be changed in the system event editor.
public struct XRackCalendarEvent: Sendable {
    public let title: String
    public let location: String
    public let notes: String
    fileprivate let start: Int64
    fileprivate let end: Int64
    fileprivate let allDay: Bool

    public static func timed(
        title: String, start: Date, end: Date, location: String = "", notes: String = ""
    ) throws -> XRackCalendarEvent {
        try XRackCalendarEvent(
            title: title, location: location, notes: notes,
            start: milliseconds(start), end: milliseconds(end), allDay: false
        )
    }

    /// The exclusive end is the first Gregorian day outside the event.
    public static func allDay(
        title: String, start: DateComponents, endExclusive: DateComponents,
        location: String = "", notes: String = ""
    ) throws -> XRackCalendarEvent {
        try XRackCalendarEvent(
            title: title, location: location, notes: notes,
            start: civilDay(start), end: civilDay(endExclusive), allDay: true
        )
    }

    private init(title: String, location: String, notes: String, start: Int64, end: Int64, allDay: Bool) throws {
        guard !title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, end > start else {
            throw XRackError(message: "The event needs a title and an end after its start.")
        }
        self.title = title
        self.location = location
        self.notes = notes
        self.start = start
        self.end = end
        self.allDay = allDay
    }

    private static func milliseconds(_ date: Date) throws -> Int64 {
        let milliseconds = (date.timeIntervalSince1970 * 1_000).rounded(.down)
        guard let result = Int64(exactly: milliseconds) else {
            throw XRackError(message: "Choose a representable event date.")
        }
        return result
    }

    private static func civilDay(_ input: DateComponents) throws -> Int64 {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = .gmt
        guard let year = input.year, (1...9999).contains(year),
              let month = input.month, (1...12).contains(month),
              let day = input.day, (1...31).contains(day),
              let date = calendar.date(from: DateComponents(year: year, month: month, day: day)),
              calendar.component(.day, from: date) == day else {
            throw XRackError(message: "Choose a valid Gregorian calendar day.")
        }
        return Int64(year * 10_000 + month * 100 + day)
    }
}

public enum XRackCalendarEventOutcome: Sendable {
    case saved
    case canceled
}

/// Presents EventKit's event editor without requesting calendar access.
@MainActor public enum XRackCalendar {
    public static func editEvent(
        _ draft: XRackCalendarEvent, from presenter: UIViewController
    ) async throws -> XRackCalendarEventOutcome {
        guard presenter.viewIfLoaded?.window != nil, presenter.presentedViewController == nil,
              !presenter.isBeingPresented, !presenter.isBeingDismissed else {
            throw XRackError(message: "Calendar editing requires a visible, idle view controller.")
        }
        return try await CalendarEditorPresentation().open(draft, from: presenter)
    }
}

@MainActor private final class CalendarEditorPresentation {
    private var controller: UIViewController?
    private var reply: CheckedContinuation<XRackCalendarEventOutcome, any Error>?
    private var canceled = false

    func open(_ draft: XRackCalendarEvent, from presenter: UIViewController) async throws -> XRackCalendarEventOutcome {
        let result = try await withTaskCancellationHandler {
            try Task.checkCancellation()
            return try await withCheckedThrowingContinuation { (reply: CheckedContinuation<XRackCalendarEventOutcome, any Error>) in
                guard let editor = xrack_ios_calendar_editor_create(
                    draft.title, draft.location, draft.notes, draft.start, draft.end, draft.allDay ? 1 : 0,
                    { [weak self] saved in self?.finish(.success(saved == 0 ? .canceled : .saved)) }
                ) else {
                    reply.resume(throwing: XRackError(message: "The event dates could not be represented by the system calendar."))
                    return
                }
                self.reply = reply
                controller = editor
                presenter.present(editor, animated: true) { [weak self] in
                    if self?.canceled == true { self?.finish(.failure(CancellationError())) }
                }
            }
        } onCancel: {
            Task { @MainActor in self.cancel() }
        }
        try Task.checkCancellation()
        return result
    }

    private func cancel() {
        canceled = true
        if controller?.isBeingPresented != true { finish(.failure(CancellationError())) }
    }

    private func finish(_ result: Result<XRackCalendarEventOutcome, any Error>) {
        guard let reply else { return }
        self.reply = nil
        let editor = controller
        controller = nil
        if let editor, editor.presentingViewController != nil {
            editor.dismiss(animated: true) { reply.resume(with: result) }
        } else {
            reply.resume(with: result)
        }
    }
}
