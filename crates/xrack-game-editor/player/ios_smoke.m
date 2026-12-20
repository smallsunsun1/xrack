#import <XCTest/XCTest.h>

@interface StudioPlayerUITest : XCTestCase
@end

@implementation StudioPlayerUITest

- (void)testPlayerPausesRotatesAndRestarts {
  self.continueAfterFailure = NO;
  XCUIApplication *app = [[XCUIApplication alloc] init];
  [app launch];
  XCUIElementQuery *all = [app descendantsMatchingType:XCUIElementTypeAny];
  XCTAssertTrue([all[@"Pause"] waitForExistenceWithTimeout:35]);
  // XRack exposes the visible scene stem as the first static text. Do not
  // assume a specific catalog name or introduce a translated label prefix.
  XCUIElement *level = app.staticTexts.firstMatch;
  XCTAssertTrue([level waitForExistenceWithTimeout:10], @"%@", app.debugDescription);
  XCTAssertGreaterThan(level.label.length, 0u);
  NSString *initial = [level.label copy];
  [[app coordinateWithNormalizedOffset:CGVectorMake(0.54, 0.48)] tap];
  [all[@"Pause"] tap];
  XCTAssertTrue([all[@"Resume"] waitForExistenceWithTimeout:8]);
  // Test background transitions in ios_lifecycle_test without XCTest's
  // injected logger. Keep rotation and the manual pause independent here.
  [XCUIDevice sharedDevice].orientation = UIDeviceOrientationLandscapeLeft;
  XCTAssertTrue([all[@"Resume"] waitForExistenceWithTimeout:10]);
  [all[@"Resume"] tap];
  XCTAssertTrue([all[@"Pause"] waitForExistenceWithTimeout:8]);
  if (all[@"Next"].enabled) {
    [all[@"Next"] tap];
    NSPredicate *changed = [NSPredicate predicateWithFormat:@"label != %@", initial];
    [self expectationForPredicate:changed evaluatedWithObject:level handler:nil];
    [self waitForExpectationsWithTimeout:15 handler:nil];
    XCTAssertGreaterThan(level.label.length, 0u);
    XCTAssertNotEqualObjects(initial, level.label);
  }
  NSString *saved = [level.label copy];
  [all[@"Save"] tap];
  XCTAssertTrue([all[@"Saved"] waitForExistenceWithTimeout:8]);
  [app terminate];
  [XCUIDevice sharedDevice].orientation = UIDeviceOrientationPortrait;
  [app launch];
  XCTAssertTrue([all[@"Pause"] waitForExistenceWithTimeout:25]);
  XCTAssertTrue([level waitForExistenceWithTimeout:10]);
  XCTAssertEqualObjects(saved, level.label);
  XCTAssertTrue(all[@"Save"].enabled);
}

@end
