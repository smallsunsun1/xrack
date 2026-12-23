#import <XCTest/XCTest.h>

@interface StudioPlayerUITest : XCTestCase
@end

@implementation StudioPlayerUITest

- (void)rotateAndResume:(XCUIApplication *)app elements:(XCUIElementQuery *)all {
  // A paused viewport stops producing animation frames. An element can
  // exist in both orientations before UIKit publishes the resized tree.
  [XCUIDevice sharedDevice].orientation = UIDeviceOrientationLandscapeLeft;
  NSPredicate *landscape = [NSPredicate predicateWithBlock:^BOOL(
      XCUIApplication *host, NSDictionary *bindings) {
    CGRect bounds = host.frame;
    if (CGRectGetWidth(bounds) <= CGRectGetHeight(bounds)) return NO;
    XCUIElement *button = all[@"Resume"];
    if (!button.exists || !button.enabled) return NO;
    CGRect frame = button.frame;
    return !CGRectIsEmpty(frame) && CGRectContainsRect(bounds, frame);
  }];
  [self expectationForPredicate:landscape evaluatedWithObject:app handler:nil];
  [self waitForExpectationsWithTimeout:15 handler:nil];
  XCUIElement *button = all[@"Resume"];
  [[button coordinateWithNormalizedOffset:CGVectorMake(0.5, 0.5)] tap];
  XCTAssertTrue([all[@"Pause"] waitForExistenceWithTimeout:8], @"%@", app.debugDescription);
}

- (void)checkFieldKit:(XCUIApplication *)app elements:(XCUIElementQuery *)all {
  [all[@"Enter the board"] tap];
  XCTAssertTrue([all[@"Equipment"] waitForExistenceWithTimeout:15], @"%@", app.debugDescription);
  [all[@"Equipment"] tap];
  XCTAssertTrue([all[@"Buy a blade · 10 coins"] waitForExistenceWithTimeout:8]);
  [all[@"Buy a blade · 10 coins"] tap];
  XCTAssertTrue([all[@"Equip blade"] waitForExistenceWithTimeout:8]);
  [all[@"Equip blade"] tap];
  XCTAssertTrue([all[@"Unequip blade"] waitForExistenceWithTimeout:8]);
  [all[@"Save"] tap];
  [all[@"Close"] tap];
  [all[@"Pause"] tap];
  XCTAssertTrue([all[@"Resume"] waitForExistenceWithTimeout:8]);
  [self rotateAndResume:app elements:all];
  [app terminate];
  [XCUIDevice sharedDevice].orientation = UIDeviceOrientationPortrait;
  [app launch];
  XCTAssertTrue([all[@"Equipment"] waitForExistenceWithTimeout:25], @"%@", app.debugDescription);
  [all[@"Equipment"] tap];
  XCTAssertTrue([all[@"Unequip blade"] waitForExistenceWithTimeout:8]);
  [all[@"Close"] tap];
  XCTAssertTrue([all[@"Arena"] waitForExistenceWithTimeout:10]);
  [all[@"Arena"] tap];
  XCTAssertTrue([all[@"Cast"] waitForExistenceWithTimeout:20], @"%@", app.debugDescription);
  [all[@"Equipment"] tap];
  XCTAssertTrue([all[@"Unequip blade"] waitForExistenceWithTimeout:8]);
  [all[@"Save"] tap];
  [all[@"Close"] tap];
  // Restore the arena after both actors have initialized their shared
  // script, group membership, timers and independent motion players.
  [app terminate];
  [app launch];
  XCTAssertTrue([all[@"Cast"] waitForExistenceWithTimeout:25], @"%@", app.debugDescription);
}

- (void)testPlayerPausesRotatesAndRestarts {
  self.continueAfterFailure = NO;
  XCUIApplication *app = [[XCUIApplication alloc] init];
  // Assertions below use English accessibility labels. Set the test
  // process locale without modifying the user's simulator preferences.
  app.launchArguments = @[ @"-AppleLanguages", @"(en)", @"-AppleLocale", @"en_US" ];
  [app launch];
  XCUIElementQuery *all = [app descendantsMatchingType:XCUIElementTypeAny];
  if ([all[@"Enter the board"] waitForExistenceWithTimeout:12]) {
    [self checkFieldKit:app elements:all];
    return;
  }
  XCTAssertTrue([all[@"Pause"] waitForExistenceWithTimeout:35], @"%@", app.debugDescription);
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
  [self rotateAndResume:app elements:all];
  if (all[@"Next"].exists && all[@"Next"].enabled) {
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
