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

  XCUIApplication *settings = [[XCUIApplication alloc] initWithBundleIdentifier:@"com.apple.Preferences"];
  XCTAssertTrue([settings waitForState:XCUIApplicationStateRunningForeground timeout:12]);
  NSPredicate *microphoneLabel = [NSPredicate predicateWithFormat:@"label IN %@",
      @[@"Microphone", @"麦克风", @"麥克風"]];
  XCUIElement *microphone = [settings.switches matchingPredicate:microphoneLabel].firstMatch;
  if (![microphone waitForExistenceWithTimeout:3]) {
    NSPredicate *appsLabel = [NSPredicate predicateWithFormat:@"identifier == %@ OR label IN %@",
        @"com.apple.settings.apps", @[@"Apps", @"App", @"应用", @"應用程式"]];
    XCUIElement *apps = [settings.buttons matchingPredicate:appsLabel].firstMatch;
    for (NSInteger attempt = 0; attempt < 9 && !apps.hittable; attempt++) {
      [settings swipeUp];
    }
    XCTAssertTrue(apps.hittable, @"%@", settings.debugDescription);
    [apps tap];
    XCUIElement *row = settings.buttons[@"XRack Permissions"].firstMatch;
    for (NSInteger attempt = 0; attempt < 7 && !row.hittable; attempt++) {
      [settings swipeUp];
    }
    XCTAssertTrue(row.hittable, @"%@", settings.debugDescription);
    [row tap];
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
