#import <XCTest/XCTest.h>

@interface PocketTasksApplicationTest : XCTestCase
@end

@implementation PocketTasksApplicationTest

- (void)testLauncherStartWithoutALink {
  XCUIApplication *app = [[XCUIApplication alloc] init];
  [app launch];
  XCUIElement *entry = [app descendantsMatchingType:XCUIElementTypeAny][@"New task"];
  XCTAssertTrue([entry waitForExistenceWithTimeout:15]);
}

- (void)testApplicationLinksAtLaunchAndAfterBackgrounding {
  XCUIApplication *app = [[XCUIApplication alloc] init];
  NSURL *notes = [NSURL URLWithString:@"xrack-pocket://notes"];
  NSURL *tasks = [NSURL URLWithString:@"xrack-pocket://tasks"];

  [app terminate];
  [app openURL:notes];
  XCTAssertTrue([app.staticTexts[@"Field notes"] waitForExistenceWithTimeout:15]);

  [app openURL:tasks];
  XCUIElement *entry = [app descendantsMatchingType:XCUIElementTypeAny][@"New task"];
  XCTAssertTrue([entry waitForExistenceWithTimeout:10]);
  [[XCUIDevice sharedDevice] pressButton:XCUIDeviceButtonHome];
  [app openURL:notes];
  XCTAssertTrue([app.staticTexts[@"Field notes"] waitForExistenceWithTimeout:10]);
}

@end
