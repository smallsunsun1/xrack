#import <XCTest/XCTest.h>

@interface XRackSpeechTest : XCTestCase
@end

@implementation XRackSpeechTest

- (void)testUtteranceFinishesThenLongSpeechCanStop {
  self.continueAfterFailure = NO;
  XCUIApplication *app = [[XCUIApplication alloc] init];
  [app launch];
  XCUIElement *read = app.buttons[@"Read aloud"];
  XCTAssertTrue([read waitForExistenceWithTimeout:15], @"%@", app.debugDescription);
  [read tap];
  XCTAssertTrue([app.staticTexts[@"Finished reading"] waitForExistenceWithTimeout:20],
                @"%@", app.debugDescription);

  XCUIElement *field = [app descendantsMatchingType:XCUIElementTypeAny][@"Text to read"];
  [field tap];
  [app typeText:@" This sentence makes the utterance longer. The speech engine should continue until we stop it."];
  [read tap];
  XCUIElement *stop = app.buttons[@"Stop"];
  XCTAssertTrue([app.staticTexts[@"Reading"] waitForExistenceWithTimeout:5], @"%@", app.debugDescription);
  XCTAssertTrue(stop.enabled);
  [stop tap];
  XCTAssertTrue([app.staticTexts[@"Reading stopped"] waitForExistenceWithTimeout:10],
                @"%@", app.debugDescription);
  XCTAssertTrue(read.enabled);
}

@end
