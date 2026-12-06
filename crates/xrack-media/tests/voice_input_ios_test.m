#import <XCTest/XCTest.h>

int xrack_check_virtual_capture(void);

@interface XRackVoiceInputTest : XCTestCase
@end

@implementation XRackVoiceInputTest

- (void)testVirtualInputDeliversCompletePcmFrames {
  XCTAssertEqual(xrack_check_virtual_capture(), 0);
}

@end
