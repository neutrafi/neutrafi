// Overlay panels for the tray popover and the volume OSD. Main thread only.
//
// A Dock app's NSWindow cannot appear over another app's full-screen Space,
// even with FullScreenAuxiliary. A non-activating NSPanel can. Tauri builds
// a TaoWindow (an NSWindow subclass whose only ivars are Rust state), and
// NSPanel adds no ivars, so swapping the class keeps the object layout.

#import <AppKit/AppKit.h>
#import <objc/runtime.h>

// The OSD never takes keyboard focus.
@interface NFOverlayPanel : NSPanel
@end
@implementation NFOverlayPanel
- (BOOL)canBecomeKeyWindow { return NO; }
- (BOOL)canBecomeMainWindow { return NO; }
@end

// The popover takes keys (Esc, arrows, B) without activating Neutrafi.
@interface NFKeyPanel : NSPanel
@end
@implementation NFKeyPanel
- (BOOL)canBecomeKeyWindow { return YES; }
- (BOOL)canBecomeMainWindow { return NO; }
@end

void nf_panel_convert(void *window, bool takes_keys) {
    NSWindow *w = (__bridge NSWindow *)window;
    object_setClass(w, takes_keys ? NFKeyPanel.class : NFOverlayPanel.class);
    w.styleMask |= NSWindowStyleMaskNonactivatingPanel;
    ((NSPanel *)w).floatingPanel = YES;
    w.level = NSStatusWindowLevel;
    w.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces |
                           NSWindowCollectionBehaviorFullScreenAuxiliary |
                           NSWindowCollectionBehaviorStationary |
                           NSWindowCollectionBehaviorIgnoresCycle;
    w.hidesOnDeactivate = NO;
}

// Show on the current Space and take keys, leaving the frontmost app active.
void nf_panel_show_key(void *window) {
    NSWindow *w = (__bridge NSWindow *)window;
    [w orderFrontRegardless];
    [w makeKeyWindow];
}

// window-vibrancy rounds its blur with NSVisualEffectView's private
// cornerRadius, which no longer clips on current macOS, so the square blur
// showed as a box around the rounded page. A mask image is the public way.
static NSImage *nf_rounded_mask(CGFloat radius) {
    CGFloat edge = radius * 2 + 1;
    NSImage *mask = [NSImage imageWithSize:NSMakeSize(edge, edge)
                                   flipped:NO
                            drawingHandler:^BOOL(NSRect rect) {
                                [NSColor.blackColor setFill];
                                [[NSBezierPath bezierPathWithRoundedRect:rect
                                                                 xRadius:radius
                                                                 yRadius:radius] fill];
                                return YES;
                            }];
    mask.capInsets = NSEdgeInsetsMake(radius, radius, radius, radius);
    mask.resizingMode = NSImageResizingModeStretch;
    return mask;
}

// Clip every blur view in the window to `radius` corners. Idempotent.
void nf_panel_round_glass(void *window, double radius) {
    NSWindow *w = (__bridge NSWindow *)window;
    NSMutableArray<NSView *> *pending = [NSMutableArray array];
    if (w.contentView) [pending addObject:w.contentView];
    while (pending.count > 0) {
        NSView *view = pending.lastObject;
        [pending removeLastObject];
        if ([view isKindOfClass:NSVisualEffectView.class]) {
            NSVisualEffectView *glass = (NSVisualEffectView *)view;
            if (glass.maskImage == nil) glass.maskImage = nf_rounded_mask(radius);
        }
        [pending addObjectsFromArray:view.subviews];
    }
}
