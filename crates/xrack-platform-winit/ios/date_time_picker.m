#import <UIKit/UIKit.h>

typedef void (^XRackDateTimeCompletion)(int32_t);

static NSCalendar *civil_calendar(void) {
    NSCalendar *calendar = [[NSCalendar alloc] initWithCalendarIdentifier:NSCalendarIdentifierGregorian];
    calendar.timeZone = [NSTimeZone timeZoneForSecondsFromGMT:0];
    return calendar;
}

static NSDate *civil_date(NSCalendar *calendar, int32_t code) {
    NSDateComponents *fields = [[NSDateComponents alloc] init];
    fields.year = code / 10000;
    fields.month = code / 100 % 100;
    fields.day = code % 100;
    fields.hour = 12;
    if (fields.year < 1 || fields.year > 9999) return nil;
    NSDate *date = [calendar dateFromComponents:fields];
    if (!date) return nil;
    NSDateComponents *actual = [calendar components:NSCalendarUnitYear | NSCalendarUnitMonth | NSCalendarUnitDay
                                           fromDate:date];
    if (actual.year != fields.year || actual.month != fields.month || actual.day != fields.day) return nil;
    return date;
}

@interface XRackDateTimeController : UIViewController
@property(nonatomic, strong) UIDatePicker *picker;
@property(nonatomic, strong) NSCalendar *calendar;
@property(nonatomic, copy) XRackDateTimeCompletion completion;
@property(nonatomic) BOOL timeOnly;
@property(nonatomic) int32_t seconds;
@end

@implementation XRackDateTimeController

- (void)viewDidLoad {
    [super viewDidLoad];
    self.view.backgroundColor = UIColor.systemBackgroundColor;

    UIButton *cancel = [UIButton buttonWithType:UIButtonTypeSystem];
    [cancel setTitle:NSLocalizedString(@"Cancel", nil) forState:UIControlStateNormal];
    cancel.accessibilityIdentifier = @"xrack-native-picker-cancel";
    [cancel addTarget:self action:@selector(cancel) forControlEvents:UIControlEventTouchUpInside];

    UILabel *title = [[UILabel alloc] init];
    title.text = self.timeOnly ? NSLocalizedString(@"Select time", nil) : NSLocalizedString(@"Select date", nil);
    title.font = [UIFont preferredFontForTextStyle:UIFontTextStyleHeadline];
    title.adjustsFontForContentSizeCategory = YES;
    title.textAlignment = NSTextAlignmentCenter;
    title.numberOfLines = 0;

    UIButton *done = [UIButton buttonWithType:UIButtonTypeSystem];
    [done setTitle:NSLocalizedString(@"Done", nil) forState:UIControlStateNormal];
    done.accessibilityIdentifier = @"xrack-native-picker-ok";
    [done addTarget:self action:@selector(accept) forControlEvents:UIControlEventTouchUpInside];

    UIStackView *header = [[UIStackView alloc] initWithArrangedSubviews:@[cancel, title, done]];
    header.alignment = UIStackViewAlignmentCenter;
    header.distribution = UIStackViewDistributionEqualSpacing;
    header.spacing = 8;

    UIStackView *content = [[UIStackView alloc] initWithArrangedSubviews:@[header, self.picker]];
    content.axis = UILayoutConstraintAxisVertical;
    content.spacing = 12;
    content.translatesAutoresizingMaskIntoConstraints = NO;
    UIScrollView *scroll = [[UIScrollView alloc] init];
    scroll.translatesAutoresizingMaskIntoConstraints = NO;
    [self.view addSubview:scroll];
    [scroll addSubview:content];
    UILayoutGuide *safe = self.view.safeAreaLayoutGuide;
    UILayoutGuide *layout = scroll.contentLayoutGuide;
    [NSLayoutConstraint activateConstraints:@[
        [cancel.heightAnchor constraintGreaterThanOrEqualToConstant:44],
        [done.heightAnchor constraintGreaterThanOrEqualToConstant:44],
        [scroll.topAnchor constraintEqualToAnchor:safe.topAnchor],
        [scroll.leadingAnchor constraintEqualToAnchor:safe.leadingAnchor],
        [scroll.trailingAnchor constraintEqualToAnchor:safe.trailingAnchor],
        [scroll.bottomAnchor constraintEqualToAnchor:safe.bottomAnchor],
        [content.topAnchor constraintEqualToAnchor:layout.topAnchor constant:12],
        [content.leadingAnchor constraintEqualToAnchor:layout.leadingAnchor constant:16],
        [content.trailingAnchor constraintEqualToAnchor:layout.trailingAnchor constant:-16],
        [content.bottomAnchor constraintEqualToAnchor:layout.bottomAnchor constant:-16],
        [content.widthAnchor constraintEqualToAnchor:scroll.frameLayoutGuide.widthAnchor constant:-32],
    ]];
}

- (void)accept {
    NSCalendarUnit units = self.timeOnly ? NSCalendarUnitHour | NSCalendarUnitMinute :
        NSCalendarUnitYear | NSCalendarUnitMonth | NSCalendarUnitDay;
    NSDateComponents *value = [self.calendar components:units fromDate:self.picker.date];
    NSInteger code = self.timeOnly ? value.hour * 3600 + value.minute * 60 + self.seconds :
        value.year * 10000 + value.month * 100 + value.day;
    [self finish:(int32_t)code];
}

- (void)cancel {
    [self finish:-1];
}

- (void)viewDidDisappear:(BOOL)animated {
    [super viewDidDisappear:animated];
    [self cancel];
}

- (void)finish:(int32_t)value {
    XRackDateTimeCompletion completion = self.completion;
    self.completion = nil;
    if (completion) completion(value);
}

@end

UIViewController *xrack_ios_date_time_picker_create(
    int32_t mode, int32_t initial, int32_t minimum, int32_t maximum,
    XRackDateTimeCompletion completion
) NS_RETURNS_RETAINED;

UIViewController *xrack_ios_date_time_picker_create(
    int32_t mode, int32_t initial, int32_t minimum, int32_t maximum,
    XRackDateTimeCompletion completion
) {
    if ((mode != 0 && mode != 1) || initial < minimum || initial > maximum) return nil;
    NSCalendar *calendar = civil_calendar();
    NSDate *start, *minDate, *maxDate;
    int32_t seconds = 0;
    if (mode == 1) {
        if (minimum < 0 || maximum >= 86400) return nil;
        seconds = initial % 60;
        NSDate *day = [NSDate dateWithTimeIntervalSinceReferenceDate:0];
        start = [day dateByAddingTimeInterval:initial - seconds];
        minDate = [day dateByAddingTimeInterval:((minimum + 59 - seconds) / 60) * 60];
        maxDate = [day dateByAddingTimeInterval:((maximum - seconds) / 60) * 60];
    } else {
        start = civil_date(calendar, initial);
        minDate = civil_date(calendar, minimum);
        maxDate = civil_date(calendar, maximum);
        if (!start || !minDate || !maxDate) return nil;
    }

    UIDatePicker *picker = [[UIDatePicker alloc] init];
    picker.datePickerMode = mode == 1 ? UIDatePickerModeTime : UIDatePickerModeDate;
    picker.preferredDatePickerStyle = mode == 1 ? UIDatePickerStyleWheels : UIDatePickerStyleInline;
    picker.calendar = calendar;
    picker.timeZone = calendar.timeZone;
    picker.minimumDate = minDate;
    picker.maximumDate = maxDate;
    picker.date = start;
    picker.accessibilityIdentifier = mode == 1 ? @"xrack-native-time-picker" : @"xrack-native-date-picker";

    XRackDateTimeController *controller = [[XRackDateTimeController alloc] init];
    controller.modalPresentationStyle = UIModalPresentationFormSheet;
    controller.preferredContentSize = CGSizeMake(408, mode == 1 ? 300 : 475);
    controller.picker = picker;
    controller.calendar = calendar;
    controller.timeOnly = mode == 1;
    controller.seconds = seconds;
    controller.completion = completion;
    return controller;
}
