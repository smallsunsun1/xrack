#import <XCTest/XCTest.h>

@interface PowerUITests : XCTestCase
@end

@implementation PowerUITests

- (void)testInitialPowerStateAndStop {
    XCUIApplication *app = [[XCUIApplication alloc] init];
    [app launch];
    XCUIElement *thermal = [app.staticTexts matchingPredicate:
        [NSPredicate predicateWithFormat:@"label IN %@", @[@"Thermal: Nominal", @"Thermal: Fair",
                                                           @"Thermal: Serious", @"Thermal: Critical"]]].firstMatch;
    XCTAssertTrue([thermal waitForExistenceWithTimeout:10]);
    XCTAssertTrue(app.staticTexts[@"Power saver: Off"].exists ||
                  app.staticTexts[@"Power saver: On"].exists);
    [app.buttons[@"Stop monitoring"] tap];
    XCTAssertTrue([app.staticTexts[@"Monitoring stopped"] waitForExistenceWithTimeout:5]);
}

@end
