#import <XCTest/XCTest.h>

@interface XRackVideoPickerTest : XCTestCase
@end

@implementation XRackVideoPickerTest

- (void)testPickedVideoCanBePlayedAndSeeked {
  self.continueAfterFailure = NO;
  XCUIApplication *app = [[XCUIApplication alloc] init];
  app.launchArguments = @[@"-AppleLanguages", @"(en)", @"-AppleLocale", @"en_US"];
  [app launch];
  XCUIElement *choose = app.buttons[@"Choose video"];
  XCTAssertTrue([choose waitForExistenceWithTimeout:18], @"%@", app.debugDescription);
  [choose tap];
  XCUIElement *notice = [app.otherElements matchingPredicate:
      [NSPredicate predicateWithFormat:@"label BEGINSWITH %@", @"Private Access to Photos"]].firstMatch;
  if ([notice waitForExistenceWithTimeout:3]) {
    [notice.buttons[@"Close"] tap];
  }
  XCUIElement *video = [app.images matchingPredicate:
      [NSPredicate predicateWithFormat:@"label BEGINSWITH[c] %@", @"Video,"]].firstMatch;
  XCTAssertTrue([video waitForExistenceWithTimeout:15], @"%@", app.debugDescription);
  [[video coordinateWithNormalizedOffset:CGVectorMake(0.5, 0.5)] tap];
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
}

@end
