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
    // MoveToActiveSpace, not CanJoinAllSpaces: a long-running app's sticky
    // window can end up pinned to one Space (seen on macOS 27) and then never
    // shows on other desktops or full-screen apps. Moving to the active Space
    // on every order-in heals that.
    w.collectionBehavior = NSWindowCollectionBehaviorMoveToActiveSpace |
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
