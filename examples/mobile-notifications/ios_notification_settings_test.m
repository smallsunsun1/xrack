#import <XCTest/XCTest.h>

@interface XRackNotificationSettingsTest : XCTestCase
@end

@implementation XRackNotificationSettingsTest

- (void)testReadsSettingsAndOpensSystemPreferences {
  self.continueAfterFailure = NO;
  XCUIApplication *app = [[XCUIApplication alloc] init];
  [app launch];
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
  [app.buttons[@"Open reminder settings"] tap];
  XCUIApplication *settings = [[XCUIApplication alloc] initWithBundleIdentifier:@"com.apple.Preferences"];
  XCTAssertTrue([settings waitForState:XCUIApplicationStateRunningForeground timeout:12]);
  [app activate];
  XCTAssertTrue([enabled waitForExistenceWithTimeout:8]);
}

@end
