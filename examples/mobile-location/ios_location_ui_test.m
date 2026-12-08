#import <CoreLocation/CoreLocation.h>
#import <TargetConditionals.h>
#import <XCTest/XCTest.h>

@interface XRackLocationTest : XCTestCase
@end

@implementation XRackLocationTest

- (XCUIApplication *)launchAndRequestLocationAllowing:(BOOL)allow {
  self.continueAfterFailure = NO;
  XCUIApplication *app = [[XCUIApplication alloc] init];
  [app resetAuthorizationStatusForResource:XCUIProtectedResourceLocation];
  [app launch];
  XCUIElement *request = app.buttons[@"Request location access"];
  XCTAssertTrue([request waitForExistenceWithTimeout:15], @"%@", app.debugDescription);
  [request tap];

  XCUIApplication *springboard =
      [[XCUIApplication alloc] initWithBundleIdentifier:@"com.apple.springboard"];
  NSArray<NSString *> *labels =
      allow ? @[@"Allow While Using App", @"使用App时允许", @"使用 App 时允许", @"在使用 App 期间允许"]
            : @[@"Don’t Allow", @"Don't Allow", @"不允许"];
  NSPredicate *title = [NSPredicate predicateWithFormat:@"label IN %@", labels];
  XCUIElement *decision = [springboard.alerts.buttons matchingPredicate:title].firstMatch;
  XCTAssertTrue([decision waitForExistenceWithTimeout:15], @"%@", springboard.debugDescription);
  [decision tap];
  // SpringBoard can expose the button while its presentation animation is running.
  if (![decision waitForNonExistenceWithTimeout:2]) {
    [decision tap];
  }
  XCTAssertTrue([decision waitForNonExistenceWithTimeout:5], @"%@", springboard.debugDescription);

  NSString *message = allow ? @"Location access granted" : @"Location access is unavailable";
  XCTAssertTrue([app.staticTexts[message] waitForExistenceWithTimeout:12], @"%@", app.debugDescription);
  return app;
}

- (void)testLocationDenial {
  [self launchAndRequestLocationAllowing:NO];
}

- (void)testObservesLocationAuthorization {
  XCUIApplication *app = [self launchAndRequestLocationAllowing:YES];
  NSPredicate *accuracy = [NSPredicate predicateWithFormat:@"label IN %@",
      @[@"Location accuracy: Precise", @"Location accuracy: Approximate"]];
  XCTAssertTrue([[app.staticTexts matchingPredicate:accuracy].firstMatch waitForExistenceWithTimeout:8],
                @"%@", app.debugDescription);
}

#if TARGET_OS_SIMULATOR
- (void)simulateLatitude:(double)latitude longitude:(double)longitude {
  CLLocation *fix = [[CLLocation alloc] initWithCoordinate:CLLocationCoordinate2DMake(latitude, longitude)
                                                  altitude:0
                                        horizontalAccuracy:5
                                          verticalAccuracy:5
                                                 timestamp:[NSDate date]];
  XCUIDevice.sharedDevice.location = [[XCUILocation alloc] initWithLocation:fix];
}

- (void)testForegroundLocations {
  XCUIApplication *app = [self launchAndRequestLocationAllowing:YES];
  [self simulateLatitude:37.332 longitude:-122.031];
  @try {
    [app.buttons[@"Get location"] tap];
    XCTAssertTrue([app.staticTexts[@"Location received"] waitForExistenceWithTimeout:30],
                  @"%@", app.debugDescription);
    XCTAssertTrue(app.staticTexts[@"37.332000, -122.031000"].exists,
                  @"%@", app.debugDescription);

    [app.buttons[@"Track location"] tap];
    XCTAssertTrue([app.staticTexts[@"Tracking location"] waitForExistenceWithTimeout:10]);
    [self simulateLatitude:37.334 longitude:-122.03];
    XCTAssertTrue([app.staticTexts[@"37.334000, -122.030000"] waitForExistenceWithTimeout:15]);
    [self simulateLatitude:37.336 longitude:-122.027];
    XCTAssertTrue([app.staticTexts[@"37.336000, -122.027000"] waitForExistenceWithTimeout:15]);
    [app.buttons[@"Stop tracking"] tap];
    XCTAssertTrue([app.staticTexts[@"Location tracking stopped"] waitForExistenceWithTimeout:10]);
    [self simulateLatitude:37.339 longitude:-122.023];
    XCTAssertTrue(app.staticTexts[@"37.336000, -122.027000"].exists);

    [app.buttons[@"Track location"] tap];
    XCTAssertTrue([app.staticTexts[@"Tracking location"] waitForExistenceWithTimeout:10]);
    XCUIApplication *settings =
        [[XCUIApplication alloc] initWithBundleIdentifier:@"com.apple.Preferences"];
    [settings launch];
    XCTAssertTrue([settings waitForState:XCUIApplicationStateRunningForeground timeout:10]);
    NSPredicate *inBackground = [NSPredicate predicateWithFormat:@"state IN %@",
        @[@(XCUIApplicationStateRunningBackground), @(XCUIApplicationStateRunningBackgroundSuspended)]];
    XCTNSPredicateExpectation *background =
        [[XCTNSPredicateExpectation alloc] initWithPredicate:inBackground object:app];
    XCTAssertEqual([XCTWaiter waitForExpectations:@[background] timeout:10], XCTWaiterResultCompleted,
                   @"App state after switching to Settings: %ld", (long)app.state);
    [app activate];
    NSString *ended = @"Location request stopped when the app left the foreground.";
    XCTAssertTrue([app.staticTexts[ended] waitForExistenceWithTimeout:10], @"%@", app.debugDescription);
    XCTAssertTrue(app.buttons[@"Track location"].exists);
  } @finally {
    XCUIDevice.sharedDevice.location = nil;
  }
}
#endif

@end
