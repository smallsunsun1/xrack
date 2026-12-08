#import <XCTest/XCTest.h>

#include "examples/ios/accessibility_test_support.h"

@interface XRackMemoryWarningTest : XCTestCase
@end

@implementation XRackMemoryWarningTest

- (id)waitForLabel:(NSString *)label {
  NSPredicate *visible = [NSPredicate predicateWithBlock:^BOOL(id object, NSDictionary *bindings) {
    return AccessibleElement(WindowAccessibilityHost(), label) != nil;
  }];
  [self expectationForPredicate:visible evaluatedWithObject:self handler:nil];
  [self waitForExpectationsWithTimeout:15 handler:nil];
  return AccessibleElement(WindowAccessibilityHost(), label);
}

- (void)testStandaloneMemoryWarningPreservesTheMountedComponent {
  self.continueAfterFailure = NO;
  XCTAssertTrue([[self waitForLabel:@"Presses: 0"] accessibilityActivate]);
  [self waitForLabel:@"Presses: 1"];

  [NSNotificationCenter.defaultCenter postNotificationName:UIApplicationDidReceiveMemoryWarningNotification
                                                    object:UIApplication.sharedApplication];
  XCTAssertTrue([[self waitForLabel:@"Presses: 1"] accessibilityActivate]);
  XCTAssertNotNil([self waitForLabel:@"Presses: 2"]);
}

@end
