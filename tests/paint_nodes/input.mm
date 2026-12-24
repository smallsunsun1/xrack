// Target only the owning process's NSWindow. No OS-wide event injection or
// accessibility permissions. Both hosts measure from local event dispatch.
#import <AppKit/NSEvent.h>
#import <Foundation/NSProcessInfo.h>
#import <dispatch/dispatch.h>
#include <initializer_list>

// The hermetic SDK contains the event interfaces but omits CoreData, a
// transitive import of AppKit's umbrella header.
@protocol ProbeWindow
- (BOOL)isVisible;
- (NSInteger)windowNumber;
- (void)sendEvent:(NSEvent *)event;
@end

@protocol ProbeApplication
- (id<ProbeWindow>)keyWindow;
@end
extern "C" id<ProbeApplication> NSApp;

static void sendClick(int index) {
    id<ProbeWindow> window = [NSApp keyWindow];
    if (window && [window isVisible]) {
        NSPoint point = NSMakePoint(48, 48);
        for (NSEventType type :
             {NSEventTypeMouseMoved, NSEventTypeLeftMouseDown, NSEventTypeLeftMouseUp}) {
            NSEvent *event =
                [NSEvent mouseEventWithType:type
                                   location:point
                              modifierFlags:0
                                  timestamp:NSProcessInfo.processInfo.systemUptime
                               windowNumber:window.windowNumber
                                    context:nil
                                eventNumber:index
                                 clickCount:1
                                   pressure:type == NSEventTypeLeftMouseDown ? 1.0 : 0.0];
            [window sendEvent:event];
        }
        ++index;
    }
    if (index <= 65) {
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 60 * NSEC_PER_MSEC),
                       dispatch_get_main_queue(), ^{
                         sendClick(index);
                       });
    }
}

extern "C" void startLocalClicks() {
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 700 * NSEC_PER_MSEC), dispatch_get_main_queue(),
                   ^{
                     sendClick(1);
                   });
}
