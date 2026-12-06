#import <XCTest/XCTest.h>

@interface XRackPermissionsTest : XCTestCase
@end

@implementation XRackPermissionsTest

- (void)checkMicrophoneWithDecision:(BOOL)allow {
  self.continueAfterFailure = NO;
  XCUIApplication *app = [[XCUIApplication alloc] init];
  [app resetAuthorizationStatusForResource:XCUIProtectedResourceMicrophone];
  [app launch];
  XCUIElement *check = app.buttons[@"Check access"];
  XCTAssertTrue([check waitForExistenceWithTimeout:15]);
  [check tap];
  NSPredicate *cameraStatus = [NSPredicate predicateWithFormat:@"label IN %@",
      @[@"Camera: Undetermined", @"Camera: Granted", @"Camera: Denied", @"Camera: Restricted"]];
  XCTAssertTrue([[app.staticTexts matchingPredicate:cameraStatus].firstMatch waitForExistenceWithTimeout:8]);
  XCTAssertTrue([app.staticTexts[@"Microphone: Undetermined"] waitForExistenceWithTimeout:8]);

  XCUIElement *request = app.buttons[@"Request microphone"];
  [request tap];
  XCUIApplication *springboard = [[XCUIApplication alloc] initWithBundleIdentifier:@"com.apple.springboard"];
  NSArray<NSString *> *labels = allow ? @[@"Allow", @"OK", @"允许"] : @[@"Don’t Allow", @"Don't Allow", @"不允许"];
  NSPredicate *title = [NSPredicate predicateWithFormat:@"label IN %@", labels];
  XCUIElement *decision = [springboard.alerts.buttons matchingPredicate:title].firstMatch;
  XCTAssertTrue([decision waitForExistenceWithTimeout:15], @"%@", springboard.debugDescription);
  [decision tap];

  NSString *status = allow ? @"Microphone: Granted" : @"Microphone: Denied";
  XCTAssertTrue([app.staticTexts[status] waitForExistenceWithTimeout:8], @"%@", app.debugDescription);
  [request tap];
  [self expectationForPredicate:[NSPredicate predicateWithFormat:@"enabled == YES"]
              evaluatedWithObject:check handler:nil];
  [self waitForExpectationsWithTimeout:6 handler:nil];
  [check tap];
  XCTAssertTrue([app.staticTexts[status] waitForExistenceWithTimeout:8]);
}

- (void)testMicrophoneGrant {
  [self checkMicrophoneWithDecision:YES];
}

- (void)testMicrophoneDenial {
  [self checkMicrophoneWithDecision:NO];
}

- (void)testOpenAppSettingsAndReturn {
  XCUIApplication *app = [[XCUIApplication alloc] init];
  [app launch];
  XCUIElement *openSettings = app.buttons[@"Open app settings"];
  XCTAssertTrue([openSettings waitForExistenceWithTimeout:15]);
  [openSettings tap];

  XCUIApplication *settings = [[XCUIApplication alloc] initWithBundleIdentifier:@"com.apple.Preferences"];
  XCTAssertTrue([settings waitForState:XCUIApplicationStateRunningForeground timeout:12]);

  [app activate];
  XCUIElement *check = app.buttons[@"Check access"];
  XCTAssertTrue([check waitForExistenceWithTimeout:8]);
  [check tap];
  NSPredicate *status = [NSPredicate predicateWithFormat:@"label IN %@",
      @[@"Microphone: Undetermined", @"Microphone: Granted", @"Microphone: Denied", @"Microphone: Restricted"]];
  XCTAssertTrue([[app.staticTexts matchingPredicate:status].firstMatch waitForExistenceWithTimeout:8]);
}

@end
