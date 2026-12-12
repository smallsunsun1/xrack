#import <XCTest/XCTest.h>

@interface XRackVideoPickerTest : XCTestCase
@end

@implementation XRackVideoPickerTest

- (void)testRecordingWithoutSystemCameraLeavesPickerAvailable {
  XCUIApplication *app = [[XCUIApplication alloc] init];
  [app launch];
  XCUIElement *record = app.buttons[@"Record video"];
  XCTAssertTrue([record waitForExistenceWithTimeout:18], @"%@", app.debugDescription);
  [record tap];
  XCUIElement *unavailable = [app.staticTexts matchingPredicate:
      [NSPredicate predicateWithFormat:@"label IN %@",
          @[@"The system camera is unavailable on this iOS device.",
            @"The system camera does not support video recording."]]].firstMatch;
  XCTAssertTrue([unavailable waitForExistenceWithTimeout:12], @"%@", app.debugDescription);
  XCTAssertTrue(app.buttons[@"Choose video"].isEnabled);
  XCTAssertFalse(app.buttons[@"Save copy"].isEnabled);
}

- (XCUIElementQuery *)openVideosIn:(XCUIApplication *)app {
  [app.buttons[@"Choose video"] tap];
  XCUIElement *notice = [app.otherElements matchingPredicate:
      [NSPredicate predicateWithFormat:@"label BEGINSWITH %@", @"Private Access to Photos"]].firstMatch;
  if ([notice waitForExistenceWithTimeout:3]) {
    [notice.buttons[@"Close"] tap];
  }
  XCUIElementQuery *videos = [app.images matchingPredicate:
      [NSPredicate predicateWithFormat:@"label BEGINSWITH[c] %@", @"Video,"]];
  XCTAssertTrue([videos.firstMatch waitForExistenceWithTimeout:15], @"%@", app.debugDescription);
  return videos;
}

- (void)testPickedVideoCanBePlayedSeekedAndSaved {
  self.continueAfterFailure = NO;
  XCUIApplication *app = [[XCUIApplication alloc] init];
  [app resetAuthorizationStatusForResource:XCUIProtectedResourcePhotos];
  app.launchArguments = @[@"-AppleLanguages", @"(en)", @"-AppleLocale", @"en_US"];
  [app launch];
  XCUIElement *choose = app.buttons[@"Choose video"];
  XCTAssertTrue([choose waitForExistenceWithTimeout:18], @"%@", app.debugDescription);
  XCUIElementQuery *videos = [self openVideosIn:app];
  NSUInteger before = videos.count;
  [[videos.firstMatch coordinateWithNormalizedOffset:CGVectorMake(0.5, 0.5)] tap];
  XCTAssertTrue([app.staticTexts[@"Video selected"] waitForExistenceWithTimeout:20], @"%@", app.debugDescription);
  XCTAssertTrue([app.staticTexts[@"Video ready"] waitForExistenceWithTimeout:20], @"%@", app.debugDescription);

  XCUIElement *progress = [app descendantsMatchingType:XCUIElementTypeAny][@"Video position"].firstMatch;
  XCTAssertTrue(progress.exists);
  XCUICoordinate *start = [progress coordinateWithNormalizedOffset:CGVectorMake(0.04, 0.5)];
  XCUICoordinate *end = [progress coordinateWithNormalizedOffset:CGVectorMake(0.8, 0.5)];
  [start pressForDuration:0.1 thenDragToCoordinate:end];
  XCTAssertTrue([app.staticTexts[@"Seek complete"] waitForExistenceWithTimeout:10], @"%@", app.debugDescription);
  [end pressForDuration:0.1 thenDragToCoordinate:start];
  XCTAssertTrue([app.staticTexts[@"Video ready"] waitForExistenceWithTimeout:10], @"%@", app.debugDescription);
  [app.buttons[@"Play"] tap];
  XCTAssertTrue([app.staticTexts[@"Playing video"] waitForExistenceWithTimeout:8], @"%@", app.debugDescription);

  [app.buttons[@"Save copy"] tap];
  XCUIApplication *system = [[XCUIApplication alloc] initWithBundleIdentifier:@"com.apple.springboard"];
  XCUIElement *alert = system.alerts.firstMatch;
  if ([alert waitForExistenceWithTimeout:15]) {
    XCUIElement *allow = [alert.buttons matchingPredicate:
        [NSPredicate predicateWithFormat:@"label IN %@", @[@"Allow", @"OK", @"Add Photos Only", @"允许", @"好", @"仅添加照片"]]].firstMatch;
    XCTAssertTrue(allow.exists, @"%@", alert.debugDescription);
    [allow tap];
    if (![allow waitForNonExistenceWithTimeout:2]) {
      [allow tap];
    }
  }
  XCTAssertTrue([app.staticTexts[@"Video saved to Photos"] waitForExistenceWithTimeout:15],
                @"%@ %@", app.debugDescription, system.debugDescription);
  XCUIElementQuery *saved = [self openVideosIn:app];
  XCTAssertTrue([[saved elementBoundByIndex:before] waitForExistenceWithTimeout:12], @"%@", app.debugDescription);
  [[saved.firstMatch coordinateWithNormalizedOffset:CGVectorMake(0.5, 0.5)] tap];
  XCTAssertTrue([app.staticTexts[@"Video selected"] waitForExistenceWithTimeout:15], @"%@", app.debugDescription);
  XCTAssertTrue([app.staticTexts[@"Video ready"] waitForExistenceWithTimeout:15], @"%@", app.debugDescription);
  [app.buttons[@"Play"] tap];
  XCTAssertTrue([app.staticTexts[@"Playing video"] waitForExistenceWithTimeout:8], @"%@", app.debugDescription);
}

@end
