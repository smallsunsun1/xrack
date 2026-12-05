#import <AppKit/AppKit.h>

#include "host_probe.hpp"
#include <algorithm>
#include <cmath>
#include <cstdlib>
#include <iostream>
#include <memory>

@interface XRackHostView : NSView {
    std::unique_ptr<xrack::EmbeddedView> _ui;
    uint32_t _width;
    uint32_t _height;
    double _scale;
    NSTimer *_timer;
    BOOL _painted;
}
- (instancetype)initWithFrame:(NSRect)frame component:(probe::HostProbe&)component;
- (void)forwardPointer:(xrack::EmbeddedView::Pointer)phase at:(NSPoint)point;
@property(nonatomic, readonly) BOOL painted;
@end

@implementation XRackHostView
@synthesize painted = _painted;
- (instancetype)initWithFrame:(NSRect)frame component:(probe::HostProbe&)component {
    self = [super initWithFrame:frame];
    if (self) {
        _width = std::max(1u, static_cast<uint32_t>(std::ceil(frame.size.width)));
        _height = std::max(1u, static_cast<uint32_t>(std::ceil(frame.size.height)));
        _scale = 1.0;
        _ui = std::make_unique<xrack::EmbeddedView>(component.embed(_width, _height));
    }
    return self;
}
- (BOOL)isFlipped { return YES; }
- (BOOL)acceptsFirstResponder { return YES; }
- (BOOL)becomeFirstResponder {
    _ui->focus(true);
    [self setNeedsDisplay:YES];
    return YES;
}
- (BOOL)resignFirstResponder {
    _ui->focus(false);
    [self setNeedsDisplay:YES];
    return YES;
}
- (void)drawRect:(NSRect)dirty {
    (void)dirty;
    const NSRect bounds = self.bounds;
    const NSRect backing = [self convertRectToBacking:bounds];
    const double scale = self.window ? self.window.backingScaleFactor : 1.0;
    const auto width = std::max(1u, static_cast<uint32_t>(std::ceil(backing.size.width)));
    const auto height = std::max(1u, static_cast<uint32_t>(std::ceil(backing.size.height)));
    try {
        if (_width != width || _height != height || _scale != scale) {
            _ui->resize(width, height, static_cast<float>(scale));
            _width = width;
            _height = height;
            _scale = scale;
        }
        const xrack::Bitmap bitmap = _ui->render();
        NSBitmapImageRep *image = [[NSBitmapImageRep alloc]
            initWithBitmapDataPlanes:nullptr pixelsWide:bitmap.width() pixelsHigh:bitmap.height()
            bitsPerSample:8 samplesPerPixel:4 hasAlpha:YES isPlanar:NO
            colorSpaceName:NSDeviceRGBColorSpace bitmapFormat:NSBitmapFormatAlphaNonpremultiplied
            bytesPerRow:bitmap.width() * 4 bitsPerPixel:32];
        if (!image) throw std::runtime_error("AppKit could not create the XRack bitmap");
        std::copy(bitmap.rgba().begin(), bitmap.rgba().end(), image.bitmapData);
        [image drawInRect:bounds fromRect:NSZeroRect operation:NSCompositingOperationSourceOver
                fraction:1.0 respectFlipped:YES hints:nil];
        _painted = YES;

        [_timer invalidate];
        if (const auto delay = _ui->next_frame_delay()) {
            _timer = [NSTimer scheduledTimerWithTimeInterval:std::max(0.001, delay->count())
                target:self selector:@selector(requestFrame:) userInfo:nil repeats:NO];
        }
    } catch (const std::exception& error) {
        std::cerr << error.what() << '\n';
    }
}
- (void)requestFrame:(NSTimer *)timer {
    (void)timer;
    [self setNeedsDisplay:YES];
}
- (void)forwardPointer:(xrack::EmbeddedView::Pointer)phase at:(NSPoint)point {
    _ui->pointer(phase, static_cast<float>(point.x), static_cast<float>(point.y));
    [self setNeedsDisplay:YES];
}
- (void)mouseDown:(NSEvent *)event {
    [self.window makeFirstResponder:self];
    [self forwardPointer:xrack::EmbeddedView::Pointer::Down
                      at:[self convertPoint:event.locationInWindow fromView:nil]];
}
- (void)mouseUp:(NSEvent *)event {
    [self forwardPointer:xrack::EmbeddedView::Pointer::Up
                      at:[self convertPoint:event.locationInWindow fromView:nil]];
}
@end

@interface XRackExampleDelegate : NSObject <NSApplicationDelegate>
@end

@implementation XRackExampleDelegate
- (BOOL)applicationShouldTerminateAfterLastWindowClosed:(NSApplication *)application {
    (void)application;
    return YES;
}
@end

int main(int argc, char **argv) {
    @autoreleasepool {
        try {
            const bool check = argc == 3 && std::string_view(argv[2]) == "--check";
            if (argc != 2 && !check) {
                throw std::runtime_error("usage: embedded_macos HOST_PROBE.mlir [--check]");
            }
            [NSApplication sharedApplication];
            [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
            __attribute__((objc_precise_lifetime)) XRackExampleDelegate *delegate =
                [[XRackExampleDelegate alloc] init];
            NSApp.delegate = delegate;

            probe::HostProbe ui(argv[1]);
            bool clicked = false;
            ui.on_search([&](std::string query) { clicked = query == "XRack"; });
            const auto frame = NSMakeRect(0, 0, 540, 220);
            NSWindow *window = [[NSWindow alloc] initWithContentRect:frame
                styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskResizable
                backing:NSBackingStoreBuffered defer:NO];
            window.title = @"AppKit host with an embedded XRack view";
            window.releasedWhenClosed = NO;
            NSView *content = window.contentView;
            NSTextField *label = [NSTextField labelWithString:@"This label belongs to the AppKit host."];
            label.frame = NSMakeRect(16, 184, 500, 24);
            label.autoresizingMask = NSViewMinYMargin | NSViewWidthSizable;
            [content addSubview:label];
            XRackHostView *view = [[XRackHostView alloc]
                initWithFrame:NSMakeRect(16, 12, 508, 160) component:ui];
            view.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
            [content addSubview:view];
            [window center];

            if (check) {
                NSBitmapImageRep *snapshot = [view bitmapImageRepForCachingDisplayInRect:view.bounds];
                [view cacheDisplayInRect:view.bounds toBitmapImageRep:snapshot];
                if (!view.painted) throw std::runtime_error("AppKit did not paint the XRack view");
                [view forwardPointer:xrack::EmbeddedView::Pointer::Down at:NSMakePoint(200, 24)];
                [view forwardPointer:xrack::EmbeddedView::Pointer::Up at:NSMakePoint(200, 24)];
                if (!clicked) throw std::runtime_error("embedded callback did not run");
                std::cout << "AppKit host received the embedded XRack callback\n";
                return EXIT_SUCCESS;
            }
            [window makeKeyAndOrderFront:nil];
            [NSApp run];
            NSApp.delegate = nil;
        } catch (const std::exception& error) {
            std::cerr << error.what() << '\n';
            return EXIT_FAILURE;
        }
    }
}
