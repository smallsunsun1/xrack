#import <XCTest/XCTest.h>

@interface XRackNotificationSettingsTest : XCTestCase
@end

@implementation XRackNotificationSettingsTest

- (void)enableNotifications:(XCUIApplication *)app {
  XCUIElement *request = app.buttons[@"Enable notifications"];
  XCTAssertTrue([request waitForExistenceWithTimeout:15], @"%@", app.debugDescription);
  XCUIElement *enabled = app.staticTexts[@"Notification sounds on"];
  XCUIElement *disabled = app.staticTexts[@"Notification sounds off"];
  if (![enabled waitForExistenceWithTimeout:3]) {
    XCTAssertTrue([disabled waitForExistenceWithTimeout:10], @"%@", app.debugDescription);
    [request tap];
    XCUIApplication *springboard =
        [[XCUIApplication alloc] initWithBundleIdentifier:@"com.apple.springboard"];
    NSPredicate *label = [NSPredicate predicateWithFormat:@"label IN %@", @[@"Allow", @"允许"]];
    XCUIElement *allow = [springboard.alerts.buttons matchingPredicate:label].firstMatch;
    if ([allow waitForExistenceWithTimeout:5]) {
      [allow tap];
    }
    XCTAssertTrue([enabled waitForExistenceWithTimeout:10], @"%@", app.debugDescription);
  }
}

- (void)testReadsSettingsAndOpensSystemPreferences {
  self.continueAfterFailure = NO;
  XCUIApplication *app = [[XCUIApplication alloc] init];
  [app launch];
  [self enableNotifications:app];
  [app.buttons[@"Open reminder settings"] tap];
  XCUIApplication *settings = [[XCUIApplication alloc] initWithBundleIdentifier:@"com.apple.Preferences"];
  XCTAssertTrue([settings waitForState:XCUIApplicationStateRunningForeground timeout:12]);
  [app activate];
  XCTAssertTrue([app.staticTexts[@"Notification sounds on"] waitForExistenceWithTimeout:8]);
}

- (void)openReminderInApp:(XCUIApplication *)app action:(NSString *)action {
  XCUIApplication *springboard =
      [[XCUIApplication alloc] initWithBundleIdentifier:@"com.apple.springboard"];
  XCUIElement *reminder = springboard.staticTexts[@"Water the plants"].firstMatch;
  if (![reminder waitForExistenceWithTimeout:12]) {
    XCUICoordinate *top = [springboard coordinateWithNormalizedOffset:CGVectorMake(0.25, 0)];
    XCUICoordinate *bottom = [springboard coordinateWithNormalizedOffset:CGVectorMake(0.25, 0.8)];
    [top pressForDuration:0.05 thenDragToCoordinate:bottom];
  }
  XCTAssertTrue([reminder waitForExistenceWithTimeout:15], @"%@", springboard.debugDescription);
  XCUICoordinate *row = [reminder coordinateWithNormalizedOffset:CGVectorMake(0.5, 0.5)];
  if (action == nil) {
    [row tap];
  } else {
    [row pressForDuration:1.0];
    XCUIElement *button = springboard.buttons[action].firstMatch;
    XCTAssertTrue([button waitForExistenceWithTimeout:8], @"%@", springboard.debugDescription);
    [button tap];
  }
  XCTAssertTrue([app waitForState:XCUIApplicationStateRunningForeground timeout:8],
                @"The system reminder did not foreground the app.");
}

- (void)testOpensColdAndWarmReminderExactlyOnce {
  self.continueAfterFailure = NO;
  XCUIApplication *app = [[XCUIApplication alloc] init];
  [app launch];
  [self enableNotifications:app];
  [app.buttons[@"Cancel reminder"] tap];
  XCTAssertTrue([app.staticTexts[@"Reminder canceled"] waitForExistenceWithTimeout:8]);

  [app.buttons[@"Schedule reminder"] tap];
  XCTAssertTrue([app.staticTexts[@"Reminder scheduled"] waitForExistenceWithTimeout:8]);
  [[XCUIDevice sharedDevice] pressButton:XCUIDeviceButtonHome];
  [app terminate];
  XCTAssertTrue([app waitForState:XCUIApplicationStateNotRunning timeout:8]);
  [self openReminderInApp:app action:nil];
  XCTAssertTrue([app.staticTexts[@"Opened plant reminder"] waitForExistenceWithTimeout:12],
                @"%@", app.debugDescription);

  [app.buttons[@"Show now"] tap];
  [self openReminderInApp:app action:nil];
  XCTAssertTrue([app.staticTexts[@"Opened plant reminder (2)"] waitForExistenceWithTimeout:12],
                @"%@", app.debugDescription);
  XCTAssertFalse([app.staticTexts[@"Opened plant reminder (3)"] waitForExistenceWithTimeout:2]);
}

- (void)testColdNotificationActionOpensItsOwnRoute {
  self.continueAfterFailure = NO;
  XCUIApplication *app = [[XCUIApplication alloc] init];
  [app launch];
  [self enableNotifications:app];
  [app.buttons[@"Cancel reminder"] tap];
  XCTAssertTrue([app.staticTexts[@"Reminder canceled"] waitForExistenceWithTimeout:8]);
  [app.buttons[@"Schedule reminder"] tap];
  XCTAssertTrue([app.staticTexts[@"Reminder scheduled"] waitForExistenceWithTimeout:8]);
  [[XCUIDevice sharedDevice] pressButton:XCUIDeviceButtonHome];
  [app terminate];
  XCTAssertTrue([app waitForState:XCUIApplicationStateNotRunning timeout:8]);
  [self openReminderInApp:app action:@"Watering log"];
  XCTAssertTrue([app.staticTexts[@"Opened watering log"] waitForExistenceWithTimeout:12],
                @"%@", app.debugDescription);
}

@end
