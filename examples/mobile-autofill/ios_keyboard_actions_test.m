#import <XCTest/XCTest.h>

#include "examples/ios/accessibility_test_support.h"

static UITextField *ActiveField(UIView *view) {
  if ([view isKindOfClass:UITextField.class] && view.isFirstResponder) {
    return (UITextField *)view;
  }
  for (UIView *child in view.subviews) {
    UITextField *field = ActiveField(child);
    if (field != nil) return field;
  }
  return nil;
}

@interface XRackKeyboardActionsTest : XCTestCase
@end

@implementation XRackKeyboardActionsTest

- (void)waitUntil:(BOOL (^)(UIView *host, UITextField *field))matches {
  NSPredicate *ready = [NSPredicate predicateWithBlock:^BOOL(id object, NSDictionary *bindings) {
    UIView *host = WindowAccessibilityHost();
    return host != nil && matches(host, ActiveField(host.window));
  }];
  [self expectationForPredicate:ready evaluatedWithObject:self handler:nil];
  [self waitForExpectationsWithTimeout:12 handler:nil];
}

- (UITextField *)edit:(NSString *)label key:(UIReturnKeyType)key {
  XCTAssertTrue([AccessibleElement(WindowAccessibilityHost(), label) accessibilityActivate]);
  [self waitUntil:^BOOL(UIView *host, UITextField *field) {
    return field != nil && field.returnKeyType == key;
  }];
  return ActiveField(WindowAccessibilityHost().window);
}

- (void)testActionsFromUIKit {
  self.continueAfterFailure = NO;
  XCTAssertEqualObjects([NSBundle.mainBundle objectForInfoDictionaryKey:@"CFBundleDevelopmentRegion"], @"en");
  [self waitUntil:^BOOL(UIView *host, UITextField *field) {
    return AccessibleElement(host, @"Ready") != nil;
  }];
  UITextField *query = [self edit:@"Find a conversation" key:UIReturnKeySearch];
  XCTAssertEqual(query.keyboardType, UIKeyboardTypeDefault);
  XCTAssertFalse([query.delegate textFieldShouldReturn:query]);
  [self waitUntil:^BOOL(UIView *host, UITextField *field) {
    return field == nil && AccessibleElement(host, @"Search submitted") != nil;
  }];

  UITextField *room = [self edit:@"Room number" key:UIReturnKeyDefault];
  XCTAssertEqual(room.keyboardType, UIKeyboardTypeASCIICapableNumberPad);
  UIToolbar *toolbar = (UIToolbar *)room.inputAccessoryView;
  XCTAssertTrue([toolbar isKindOfClass:UIToolbar.class]);
  UIBarButtonItem *previous = toolbar.items.lastObject;
  XCTAssertEqualObjects(previous.title, @"Previous");
  [room insertText:@"47"];
  XCTAssertTrue([UIApplication.sharedApplication sendAction:previous.action
                                                        to:previous.target from:previous forEvent:nil]);
  [self waitUntil:^BOOL(UIView *host, UITextField *field) {
    return field != nil && field.returnKeyType == UIReturnKeyGo &&
           field.keyboardType == UIKeyboardTypeURL && AccessibleElement(host, @"Room confirmed") != nil;
  }];
  UITextField *link = ActiveField(WindowAccessibilityHost().window);
  XCTAssertFalse([link.delegate textFieldShouldReturn:link]);
  [self waitUntil:^BOOL(UIView *host, UITextField *field) {
    return field == nil && AccessibleElement(host, @"Link submitted") != nil;
  }];

  UITextField *composer = [self edit:@"Message" key:UIReturnKeySend];
  XCTAssertNil(composer.inputAccessoryView);
  XCTAssertFalse([composer.delegate textFieldShouldReturn:composer]);
  for (NSString *text in @[@"Hello", @"Again"]) {
    [composer insertText:text];
    NSString *status = [text isEqualToString:@"Hello"] ? @"Sent 1 / Hello" : @"Sent 2 / Again";
    XCTAssertFalse([composer.delegate textFieldShouldReturn:composer]);
    [self waitUntil:^BOOL(UIView *host, UITextField *field) {
      return field == composer && field.text.length == 0 && field.returnKeyType == UIReturnKeySend &&
             AccessibleElement(host, status) != nil;
    }];
  }
}

@end
