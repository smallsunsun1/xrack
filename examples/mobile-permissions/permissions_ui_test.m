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
  NSPredicate *usage = [NSPredicate predicateWithFormat:@"label CONTAINS %@ OR label CONTAINS %@",
      @"Demonstrate microphone authorization without recording audio.",
      @"演示麦克风授权流程，示例不会录音。"];
  XCTAssertTrue([[springboard.alerts.staticTexts matchingPredicate:usage].firstMatch
      waitForExistenceWithTimeout:5], @"%@", springboard.alerts.firstMatch.debugDescription);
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
  self.continueAfterFailure = NO;
  XCUIApplication *settings = [[XCUIApplication alloc] initWithBundleIdentifier:@"com.apple.Preferences"];
  // Start from a known settings hierarchy even after a previous run changed it.
  if (settings.state != XCUIApplicationStateNotRunning) [settings terminate];
  XCUIApplication *app = [[XCUIApplication alloc] init];
  [app resetAuthorizationStatusForResource:XCUIProtectedResourceMicrophone];
  [app launch];
  XCTAssertTrue([app.staticTexts[@"Microphone: Undetermined"] waitForExistenceWithTimeout:12]);
  [app.buttons[@"Request microphone"] tap];
  XCUIApplication *springboard = [[XCUIApplication alloc] initWithBundleIdentifier:@"com.apple.springboard"];
  NSPredicate *denyLabel = [NSPredicate predicateWithFormat:@"label IN %@",
      @[@"Don’t Allow", @"Don't Allow", @"不允许"]];
  XCUIElement *deny = [springboard.alerts.buttons matchingPredicate:denyLabel].firstMatch;
  XCTAssertTrue([deny waitForExistenceWithTimeout:12]);
  [deny tap];
  XCTAssertTrue([app.staticTexts[@"Microphone: Denied"] waitForExistenceWithTimeout:8]);
  XCUIElement *openSettings = app.buttons[@"Open app settings"];
  XCTAssertTrue([openSettings waitForExistenceWithTimeout:15]);
  [openSettings tap];

  XCTAssertTrue([settings waitForState:XCUIApplicationStateRunningForeground timeout:12]);
  NSPredicate *microphoneLabel = [NSPredicate predicateWithFormat:@"label IN %@",
      @[@"Microphone", @"麦克风", @"麥克風"]];
  XCUIElement *microphone = [settings.switches matchingPredicate:microphoneLabel].firstMatch;
  if (![microphone waitForExistenceWithTimeout:3]) {
    // Some simulator runtimes open the root of Settings and have an empty
    // Apps list. Privacy & Security still lists the real switch by bundle ID.
    XCUIElement *privacy = settings.buttons[@"com.apple.settings.privacyAndSecurity"].firstMatch;
    for (NSInteger attempt = 0; attempt < 7 && !(privacy.exists && privacy.hittable); attempt++) {
      [settings swipeUp];
    }
    XCTAssertTrue(privacy.hittable, @"%@", settings.debugDescription);
    [privacy tap];
    XCUIElement *devices = settings.buttons[@"MICROPHONE"].firstMatch;
    for (NSInteger attempt = 0; attempt < 7 && !(devices.exists && devices.hittable); attempt++) {
      [settings swipeUp];
    }
    XCTAssertTrue(devices.hittable, @"%@", settings.debugDescription);
    [devices tap];
    microphone = settings.switches[@"dev.xrack.mobile-permissions"].firstMatch;
  }
  XCTAssertTrue([microphone waitForExistenceWithTimeout:12], @"%@", settings.debugDescription);
  [[microphone coordinateWithNormalizedOffset:CGVectorMake(0.9, 0.5)] tap];
  [self expectationForPredicate:[NSPredicate predicateWithFormat:@"value == %@", @"1"]
              evaluatedWithObject:microphone handler:nil];
  [self waitForExpectationsWithTimeout:5 handler:nil];
  if (app.state == XCUIApplicationStateNotRunning) {
    [app launch];
  } else {
    [app activate];
  }
  XCTAssertTrue([app.staticTexts[@"Microphone: Granted"] waitForExistenceWithTimeout:10]);
}

@end
