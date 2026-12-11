#import <XCTest/XCTest.h>

@interface XRackDisplayFrameTest : XCTestCase
@end

@implementation XRackDisplayFrameTest

- (void)testStandaloneAnimationUsesDisplayFramesAfterReactivation {
  self.continueAfterFailure = NO;
  XCUIApplication *app = [[XCUIApplication alloc] init];
  [app launch];
  XCUIElement *start = app.buttons[@"Start frame sample"];
  XCTAssertTrue([start waitForExistenceWithTimeout:30]);

  for (NSInteger run = 1; run <= 4; ++run) {
    if (run == 3) {
      [[XCUIDevice sharedDevice] pressButton:XCUIDeviceButtonHome];
      [app activate];
      NSPredicate *ready = [NSPredicate predicateWithBlock:^BOOL(id object, NSDictionary *bindings) {
        return start.exists && start.hittable;
      }];
      [self expectationForPredicate:ready evaluatedWithObject:start handler:nil];
      [self waitForExpectationsWithTimeout:10 handler:nil];
    }
    if (run == 2) {
      [app.buttons[@"Cap at 15 FPS"] tap];
    } else if (run == 4) {
      [app.buttons[@"Use display rate"] tap];
    }
    [start tap];
    NSString *prefix = [NSString stringWithFormat:@"Frame sample %ld: ", (long)run];
    NSPredicate *finished = [NSPredicate predicateWithFormat:@"label BEGINSWITH %@", prefix];
    XCUIElement *sample = [app.staticTexts matchingPredicate:finished].firstMatch;
    XCTAssertTrue([sample waitForExistenceWithTimeout:6]);
    NSInteger callbacks = [[sample.label substringFromIndex:prefix.length] integerValue];
    NSLog(@"XRack standalone iOS frame sample %ld: %ld callbacks in one second", (long)run, (long)callbacks);
    BOOL limited = run == 2 || run == 3;
    XCTAssertGreaterThanOrEqual(callbacks, limited ? 8 : 20);
    XCTAssertLessThanOrEqual(callbacks, limited ? 18 : 240);
  }
  [app.buttons[@"Finish capture"] tap];
  NSPredicate *closed = [NSPredicate predicateWithBlock:^BOOL(id object, NSDictionary *bindings) {
    return !start.exists;
  }];
  [self expectationForPredicate:closed evaluatedWithObject:start handler:nil];
  [self waitForExpectationsWithTimeout:8 handler:nil];
}

- (void)testFlickSettlesOnTheNextDisplayFrames {
  self.continueAfterFailure = NO;
  XCUIApplication *app = [[XCUIApplication alloc] init];
  [app launch];
  XCUIElement *scroll = [app descendantsMatchingType:XCUIElementTypeAny][@"Flick sample"];
  XCTAssertTrue([scroll waitForExistenceWithTimeout:30]);
  XCTAssertTrue(app.staticTexts[@"Kinetic frames: 0"].exists);
  [scroll swipeUpWithVelocity:XCUIGestureVelocityFast];
  NSString *samplePrefix = @"Kinetic frames: ";
  NSPredicate *coasting = [NSPredicate predicateWithFormat:@"label BEGINSWITH %@ AND label != %@",
      samplePrefix, @"Kinetic frames: 0"];
  XCUIElement *samples = [app.staticTexts matchingPredicate:coasting].firstMatch;
  XCTAssertTrue([samples waitForExistenceWithTimeout:5]);
  NSPredicate *idle = [NSPredicate predicateWithFormat:@"label BEGINSWITH %@", @"Scroll settled "];
  XCUIElement *position = [app.staticTexts matchingPredicate:idle].firstMatch;
  XCTAssertTrue([position waitForExistenceWithTimeout:5]);
  CGFloat offset = [[position.label substringFromIndex:[@"Scroll settled " length]] doubleValue];
  NSInteger frames = [[samples.label substringFromIndex:samplePrefix.length] integerValue];
  NSLog(@"XRack standalone iOS flick settled at %.1f logical pixels after %ld kinetic frames", offset, (long)frames);
  XCTAssertGreaterThanOrEqual(frames, 2);
  XCTAssertGreaterThan(offset, 0);
}

@end
