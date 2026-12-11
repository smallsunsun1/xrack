#import <XCTest/XCTest.h>

@interface MotionUITests : XCTestCase
@end

@implementation MotionUITests

- (void)testUnavailableSensorsKeepAppResponsive {
    XCUIApplication *app = [[XCUIApplication alloc] init];
    [app launch];
    XCTAssertTrue([app.staticTexts[@"Motion idle"] waitForExistenceWithTimeout:10]);

    [app.buttons[@"Start motion"] tap];
    XCTAssertTrue([app.staticTexts[@"Motion unavailable"] waitForExistenceWithTimeout:5]);
    XCTAssertTrue(app.staticTexts[@"The Accelerometer is unavailable."].exists);
    XCTAssertTrue(app.staticTexts[@"The Gyroscope is unavailable."].exists);

    [app.buttons[@"Stop motion"] tap];
    XCTAssertTrue([app.staticTexts[@"Motion stopped"] waitForExistenceWithTimeout:5]);
    [app.buttons[@"Start motion"] tap];
    XCTAssertTrue([app.staticTexts[@"Motion unavailable"] waitForExistenceWithTimeout:5]);
}

@end
