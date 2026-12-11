#import <XCTest/XCTest.h>

@interface XRackNetworkImageTest : XCTestCase
@end

@implementation XRackNetworkImageTest

- (void)loadURL:(NSString *)url inApplication:(XCUIApplication *)app {
  XCUIElement *field = [app descendantsMatchingType:XCUIElementTypeAny][@"Image URL"];
  XCTAssertTrue([field waitForExistenceWithTimeout:15], @"%@", app.debugDescription);
  [field tap];
  [app typeText:url];
  [app.buttons[@"Load image"] tap];
}

- (void)testHTTPErrorSuccessfulImageAndClear {
  self.continueAfterFailure = NO;
  NSString *port = NSProcessInfo.processInfo.environment[@"NETWORK_PHOTO_TEST_PORT"];
  XCTAssertTrue(port.integerValue > 0, @"Set NETWORK_PHOTO_TEST_PORT to the local fixture server port.");
  NSString *origin = [NSString stringWithFormat:@"http://127.0.0.1:%@", port];
  XCUIApplication *app = [[XCUIApplication alloc] init];
  [app launch];

  [self loadURL:[origin stringByAppendingString:@"/missing.png"] inApplication:app];
  XCTAssertTrue([app.staticTexts[@"Image unavailable"] waitForExistenceWithTimeout:20],
                @"%@", app.debugDescription);
  NSPredicate *notFound = [NSPredicate predicateWithFormat:@"label CONTAINS %@", @"404"];
  XCTAssertTrue([app.staticTexts matchingPredicate:notFound].firstMatch.exists);
  XCTAssertTrue(app.buttons[@"Retry"].enabled);

  [app terminate];
  [app launch];
  [self loadURL:[origin stringByAppendingString:@"/photo.png"] inApplication:app];
  XCTAssertTrue([app.staticTexts[@"Image ready"] waitForExistenceWithTimeout:20],
                @"%@", app.debugDescription);
  [app.buttons[@"Clear"] tap];
  XCTAssertTrue([app.staticTexts[@"Enter an image URL"] waitForExistenceWithTimeout:5],
                @"%@", app.debugDescription);
  [app.buttons[@"Load image"] tap];
  XCTAssertTrue([app.staticTexts[@"Image ready"] waitForExistenceWithTimeout:20],
                @"%@", app.debugDescription);
}

@end
