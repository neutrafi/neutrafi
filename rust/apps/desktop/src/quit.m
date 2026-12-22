// Asks before macOS ends the app. Command-Q, Quit in the app menu, Quit in the
// Dock and a quit from another app or script all go through
// `applicationShouldTerminate:`, which tao's app delegate does not have: no
// answer means yes. Main thread only.

#import <AppKit/AppKit.h>
#import <objc/runtime.h>
#include <stdbool.h>

typedef bool (*NFMayQuit)(void);

static NFMayQuit g_may_quit;

static NSUInteger nf_should_terminate(__unused id self, __unused SEL command,
                                      __unused NSApplication *sender) {
    // A logout, restart or shutdown gives its reason in the quit event, and
    // Neutrafi must not hold it up. The other ways to quit give none.
    NSAppleEventDescriptor *event = NSAppleEventManager.sharedAppleEventManager.currentAppleEvent;
    if ([event attributeDescriptorForKeyword:kAEQuitReason] != nil) return NSTerminateNow;
    return g_may_quit() ? NSTerminateNow : NSTerminateCancel;
}

// Returns whether the question is in place.
bool nf_ask_before_quit(NFMayQuit may_quit) {
    g_may_quit = may_quit;
    return class_addMethod([NSApp.delegate class], @selector(applicationShouldTerminate:),
                           (IMP)nf_should_terminate, "Q@:@");
}
