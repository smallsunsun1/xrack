#import <EventKitUI/EventKitUI.h>
#import <objc/runtime.h>
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wnullability-completeness"
#include <xrack/host.h>
#pragma clang diagnostic pop

@interface XRackCalendarEditorDelegate : NSObject <EKEventEditViewDelegate>
@property(nonatomic, strong) EKEventStore *store;
@property(nonatomic, copy) xrack_ios_calendar_editor_reply reply;
@end

@implementation XRackCalendarEditorDelegate

- (void)eventEditViewController:(EKEventEditViewController *)controller
           didCompleteWithAction:(EKEventEditViewAction)action {
    xrack_ios_calendar_editor_reply reply = self.reply;
    self.reply = nil;
    if (reply) reply(action == EKEventEditViewActionSaved);
}

@end

static NSDate *civil_date(int64_t value) {
    NSCalendar *calendar = [[NSCalendar alloc] initWithCalendarIdentifier:NSCalendarIdentifierGregorian];
    NSDateComponents *parts = [NSDateComponents new];
    parts.year = value / 10000;
    parts.month = value / 100 % 100;
    parts.day = value % 100;
    if (parts.year < 1 || parts.year > 9999) return nil;
    NSDate *date = [calendar dateFromComponents:parts];
    if (!date) return nil;
    NSDateComponents *actual = [calendar components:NSCalendarUnitYear | NSCalendarUnitMonth | NSCalendarUnitDay
                                           fromDate:date];
    if (parts.year != actual.year || parts.month != actual.month || parts.day != actual.day) return nil;
    return [calendar startOfDayForDate:date];
}

UIViewController *xrack_ios_calendar_editor_create(
    NSString *title, NSString *location, NSString *notes, int64_t start, int64_t end, int32_t all_day,
    xrack_ios_calendar_editor_reply reply
) {
    NSDate *startDate = all_day ? civil_date(start) : [NSDate dateWithTimeIntervalSince1970:start / 1000.0];
    NSDate *endDate = all_day ? civil_date(end) : [NSDate dateWithTimeIntervalSince1970:end / 1000.0];
    if (!startDate || !endDate || [startDate compare:endDate] != NSOrderedAscending) return nil;
    // EventKit's editor shows the day containing endDate as the last day.
    // Convert the exclusive boundary locally so DST changes keep the same civil day.
    if (all_day) endDate = [endDate dateByAddingTimeInterval:-1];

    XRackCalendarEditorDelegate *delegate = [XRackCalendarEditorDelegate new];
    delegate.store = [EKEventStore new];
    delegate.reply = reply;
    EKEvent *event = [EKEvent eventWithEventStore:delegate.store];
    event.title = title;
    if (location.length) event.location = location;
    if (notes.length) event.notes = notes;
    event.allDay = all_day != 0;
    event.startDate = startDate;
    event.endDate = endDate;

    // EventKitUI shows the user's calendars in its own process. The host only
    // supplies the draft and does not access or write the calendar database.
    EKEventEditViewController *editor = [EKEventEditViewController new];
    editor.eventStore = delegate.store;
    editor.event = event;
    editor.editViewDelegate = delegate;
    static uint8_t delegate_key;
    objc_setAssociatedObject(editor, &delegate_key, delegate, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    return editor;
}
