#import <XCTest/XCTest.h>

@interface XRackVoiceNoteTest : XCTestCase
@end

@implementation XRackVoiceNoteTest

- (void)testRecordsStopsAndOpensTheExportPicker {
  self.continueAfterFailure = NO;
  XCUIApplication *app = [[XCUIApplication alloc] init];
  app.launchEnvironment = @{@"XRACK_MEDIA_TEST_AUDIO": @"1"};
  app.launchArguments = @[@"-AppleLanguages", @"(en)", @"-AppleLocale", @"en_US"];
  [app launch];
  XCTAssertTrue([app.buttons[@"Start microphone"] waitForExistenceWithTimeout:16], @"%@", app.debugDescription);
  XCUIElement *record = app.buttons[@"Record note"];
  for (int attempt = 0; attempt < 3 && !record.hittable; ++attempt) {
    [app swipeUp];
  }
  XCTAssertTrue(record.hittable, @"%@", app.debugDescription);
  [record tap];

  XCUIApplication *system = [[XCUIApplication alloc] initWithBundleIdentifier:@"com.apple.springboard"];
  XCUIElement *allow = [system.alerts.buttons matchingPredicate:[NSPredicate predicateWithFormat:
      @"label IN %@", @[@"Allow", @"OK", @"允许", @"好"]]].firstMatch;
  if ([allow waitForExistenceWithTimeout:6]) {
    [allow tap];
    if (![allow waitForNonExistenceWithTimeout:2]) {
      [allow tap];
    }
  }
  XCTAssertTrue([app.staticTexts[@"Recording voice note"] waitForExistenceWithTimeout:12], @"%@", app.debugDescription);
  [NSThread sleepForTimeInterval:11];
  [app.buttons[@"Stop recording"] tap];
  XCTAssertTrue([app.staticTexts[@"Recording ready"] waitForExistenceWithTimeout:12], @"%@", app.debugDescription);
  XCTAssertTrue(app.buttons[@"Play note"].enabled);
  [app.buttons[@"Play note"] tap];
  XCTAssertTrue([app.staticTexts[@"Playing note"] waitForExistenceWithTimeout:3], @"%@", app.debugDescription);
  [app.buttons[@"Export WAV"] tap];
  XCUIElement *cancel = [app.buttons matchingPredicate:[NSPredicate predicateWithFormat:
      @"label IN %@", @[@"Cancel", @"取消"]]].firstMatch;
  XCTAssertTrue([cancel waitForExistenceWithTimeout:14], @"%@", app.debugDescription);
  [cancel tap];
  XCTAssertTrue([app.staticTexts[@"Export canceled"] waitForExistenceWithTimeout:10], @"%@", app.debugDescription);
  XCTAssertTrue(app.buttons[@"Export WAV"].enabled);
}

@end
