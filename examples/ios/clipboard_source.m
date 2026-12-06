#import <UIKit/UIKit.h>

@interface ClipboardFixtureDelegate : UIResponder<UIWindowSceneDelegate>
@property(nonatomic, strong) UIWindow *window;
@end

@implementation ClipboardFixtureDelegate

- (void)scene:(UIScene *)scene
    willConnectToSession:(UISceneSession *)session
                 options:(UISceneConnectionOptions *)options {
  if (![scene isKindOfClass:UIWindowScene.class]) {
    return;
  }
  UIViewController *controller = [[UIViewController alloc] init];
  controller.view.backgroundColor = UIColor.systemBackgroundColor;

  UIButton *copy = [UIButton buttonWithType:UIButtonTypeSystem];
  [copy setTitle:@"Copy fixture text" forState:UIControlStateNormal];
  [copy addTarget:self action:@selector(copyText:) forControlEvents:UIControlEventTouchUpInside];
  copy.translatesAutoresizingMaskIntoConstraints = NO;
  [controller.view addSubview:copy];
  [NSLayoutConstraint activateConstraints:@[
    [copy.centerXAnchor constraintEqualToAnchor:controller.view.centerXAnchor],
    [copy.centerYAnchor constraintEqualToAnchor:controller.view.centerYAnchor],
    [copy.heightAnchor constraintGreaterThanOrEqualToConstant:44],
  ]];

  self.window = [[UIWindow alloc] initWithWindowScene:(UIWindowScene *)scene];
  self.window.rootViewController = controller;
  [self.window makeKeyAndVisible];
}

- (void)copyText:(UIButton *)sender {
  UIPasteboard.generalPasteboard.string = @"clipboard sample";
  [sender setTitle:@"Fixture text copied" forState:UIControlStateNormal];
}

@end

int main(int argc, char *argv[]) {
  @autoreleasepool {
    return UIApplicationMain(argc, argv, nil, nil);
  }
}
