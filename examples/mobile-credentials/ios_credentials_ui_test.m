#import <XCTest/XCTest.h>

@interface XRackCredentialsTest : XCTestCase
@end

@implementation XRackCredentialsTest

- (void)tap:(NSString *)button expect:(NSString *)status inApp:(XCUIApplication *)app {
  XCUIElement *action = app.buttons[button];
  XCTAssertTrue([action waitForExistenceWithTimeout:15], @"%@", app.debugDescription);
  [action tap];
  XCTAssertTrue([app.staticTexts[status] waitForExistenceWithTimeout:8], @"%@", app.debugDescription);
}

- (void)testCredentialSurvivesRelaunchAndCanBeRemoved {
  self.continueAfterFailure = NO;
  XCUIApplication *app = [[XCUIApplication alloc] init];
  [app launch];
  [self tap:@"Remove credential" expect:@"Credential removed" inApp:app];
  [self tap:@"Read credential" expect:@"No credential saved" inApp:app];
  [self tap:@"Save sample" expect:@"Sample saved" inApp:app];
  [self tap:@"Read credential" expect:@"Sample credential found" inApp:app];
  [self tap:@"Replace sample" expect:@"Replacement saved" inApp:app];
  [app terminate];
  [app launch];
  [self tap:@"Read credential" expect:@"Replacement credential found" inApp:app];
  [self tap:@"Remove credential" expect:@"Credential removed" inApp:app];
  [self tap:@"Read credential" expect:@"No credential saved" inApp:app];
  [self tap:@"Remove credential" expect:@"Credential removed" inApp:app];
}

@end
