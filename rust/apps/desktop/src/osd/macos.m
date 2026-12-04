// Make the OSD window a non-activating overlay. Main thread only.

#import <AppKit/AppKit.h>

void nf_osd_configure(void *window) {
    NSWindow *w = (__bridge NSWindow *)window;
    w.level = NSStatusWindowLevel;
    w.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces |
                           NSWindowCollectionBehaviorFullScreenAuxiliary |
                           NSWindowCollectionBehaviorStationary |
                           NSWindowCollectionBehaviorIgnoresCycle;
    w.ignoresMouseEvents = YES;
    w.hasShadow = NO;
    w.opaque = NO;
    w.backgroundColor = NSColor.clearColor;
    w.hidesOnDeactivate = NO;
}

// Order front without making the window key or activating Neutrafi.
void nf_osd_show(void *window) { [(__bridge NSWindow *)window orderFrontRegardless]; }

void nf_osd_hide(void *window) { [(__bridge NSWindow *)window orderOut:nil]; }
