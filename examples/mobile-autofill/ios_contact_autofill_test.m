#import <XCTest/XCTest.h>

#include "examples/ios/accessibility_test_support.h"

static UITextField *FocusedTextField(UIView *view) {
  if ([view isKindOfClass:UITextField.class] && view.isFirstResponder) {
    return (UITextField *)view;
  }
  for (UIView *child in view.subviews) {
    UITextField *field = FocusedTextField(child);
    if (field != nil) return field;
  }
  return nil;
}

@interface XRackContactAutofillTest : XCTestCase
@end

@implementation XRackContactAutofillTest

- (void)testStandalonePublishesShippingFieldPurposesInUIKit {
  self.continueAfterFailure = NO;
  NSString *entry = @"Enter shipping details";
  NSPredicate *ready = [NSPredicate predicateWithBlock:^BOOL(id object, NSDictionary *bindings) {
    return AccessibleElement(WindowAccessibilityHost(), entry) != nil;
  }];
  [self expectationForPredicate:ready evaluatedWithObject:self handler:nil];
  [self waitForExpectationsWithTimeout:15 handler:nil];
  UIView *host = WindowAccessibilityHost();
  XCTAssertTrue([AccessibleElement(host, entry) accessibilityActivate]);

  NSArray<UITextContentType> *purposes = @[
    UITextContentTypeName, UITextContentTypeGivenName, UITextContentTypeMiddleName,
    UITextContentTypeFamilyName, UITextContentTypeEmailAddress, UITextContentTypeTelephoneNumber,
    UITextContentTypeFullStreetAddress, UITextContentTypeStreetAddressLine1,
    UITextContentTypeStreetAddressLine2, UITextContentTypeAddressCity, UITextContentTypeAddressState,
    UITextContentTypeSublocality, UITextContentTypePostalCode, UITextContentTypeCountryName,
  ];
  for (UITextContentType purpose in purposes) {
    NSPredicate *published = [NSPredicate predicateWithBlock:^BOOL(UIView *view, NSDictionary *bindings) {
      return [FocusedTextField(view.window).textContentType isEqualToString:purpose];
    }];
    [self expectationForPredicate:published evaluatedWithObject:host handler:nil];
    [self waitForExpectationsWithTimeout:5 handler:nil];
    UITextField *field = FocusedTextField(host.window);
    XCTAssertEqualObjects(field.textContentType, purpose);
    if ([purpose isEqualToString:UITextContentTypeEmailAddress]) {
      XCTAssertEqual(field.keyboardType, UIKeyboardTypeEmailAddress);
    }
    if ([purpose isEqualToString:UITextContentTypeTelephoneNumber]) {
      XCTAssertEqual(field.keyboardType, UIKeyboardTypePhonePad);
    }
    if (![purpose isEqualToString:purposes.lastObject]) {
      XCTAssertFalse([field.delegate textFieldShouldReturn:field]);
    }
  }
}

@end
