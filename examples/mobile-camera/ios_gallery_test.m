#import <XCTest/XCTest.h>

@interface XRackGalleryTest : XCTestCase
@end

@implementation XRackGalleryTest

- (XCUIElementQuery *)choosePhotosInApplication:(XCUIApplication *)app {
  [app.buttons[@"Choose photos"] tap];
  NSPredicate *label = [NSPredicate predicateWithFormat:
      @"label BEGINSWITH[c] %@ OR label BEGINSWITH %@", @"Photo,", @"照片"];
  XCUIElementQuery *photos = [app.images matchingPredicate:label];
  XCTAssertTrue([photos.firstMatch waitForExistenceWithTimeout:15], @"Seed a photo before running this test. %@", app.debugDescription);
  return photos;
}

- (XCUIApplication *)launchAndSelectPhoto:(NSUInteger *)count {
  self.continueAfterFailure = NO;
  XCUIApplication *app = [[XCUIApplication alloc] init];
  [app resetAuthorizationStatusForResource:XCUIProtectedResourcePhotos];
  app.launchArguments = @[@"-AppleLanguages", @"(en)", @"-AppleLocale", @"en_US"];
  [app launch];
  XCTAssertTrue([app.buttons[@"Choose photos"] waitForExistenceWithTimeout:20], @"%@", app.debugDescription);
  XCUIElementQuery *photos = [self choosePhotosInApplication:app];
  *count = photos.count;
  [[photos.firstMatch coordinateWithNormalizedOffset:CGVectorMake(0.5, 0.5)] tap];
  XCUIElement *add = [app.buttons matchingPredicate:
      [NSPredicate predicateWithFormat:
          @"identifier == %@ OR label BEGINSWITH[c] %@ OR label IN %@", @"Add", @"Add",
          @[@"Done", @"完成", @"添加"]]].firstMatch;
  XCTAssertTrue([add waitForExistenceWithTimeout:8], @"%@", app.debugDescription);
  [add tap];
  XCTAssertTrue([app.staticTexts[@"1 photo selected"] waitForExistenceWithTimeout:15], @"%@", app.debugDescription);
  return app;
}

- (void)openPermissionPromptInApplication:(XCUIApplication *)app granting:(BOOL)grant {
  [app.buttons[@"Save to Photos"] tap];
  XCUIApplication *system = [[XCUIApplication alloc] initWithBundleIdentifier:@"com.apple.springboard"];
  NSArray<NSString *> *labels = grant ? @[@"OK", @"Allow", @"Add Photos Only", @"好", @"允许", @"仅添加照片"]
                                      : @[@"Don’t Allow", @"Don't Allow", @"不允许"];
  XCUIElement *action = [system.alerts.buttons matchingPredicate:
      [NSPredicate predicateWithFormat:@"label IN %@", labels]].firstMatch;
  XCTAssertTrue([action waitForExistenceWithTimeout:12], @"%@", system.debugDescription);
  [action tap];
  if (![action waitForNonExistenceWithTimeout:2]) {
    [action tap];
  }
}

- (void)testDenialKeepsThePhotoSelected {
  NSUInteger count = 0;
  XCUIApplication *app = [self launchAndSelectPhoto:&count];
  [self openPermissionPromptInApplication:app granting:NO];
  XCTAssertTrue([app.staticTexts[@"Photo library access denied."] waitForExistenceWithTimeout:12],
                @"%@", app.debugDescription);
  XCTAssertTrue(app.buttons[@"Save to Files"].isEnabled);
  XCTAssertEqual([self choosePhotosInApplication:app].count, count);
}

- (void)testSaveAddsACopyToTheSystemPhotoPicker {
  NSUInteger count = 0;
  XCUIApplication *app = [self launchAndSelectPhoto:&count];
  [self openPermissionPromptInApplication:app granting:YES];
  XCTAssertTrue([app.staticTexts[@"Photo saved to Photos"] waitForExistenceWithTimeout:12],
                @"%@", app.debugDescription);
  XCUIElementQuery *photos = [self choosePhotosInApplication:app];
  XCTAssertTrue([[photos elementBoundByIndex:count] waitForExistenceWithTimeout:12],
                @"The gallery did not show the added photo. %@", app.debugDescription);
}

@end
