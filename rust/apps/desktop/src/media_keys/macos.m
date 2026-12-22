// Volume-key event tap. The Rust side decodes each NX_SYSDEFINED event and
// decides whether to swallow it; this file only owns the CoreGraphics tap. The
// mask has no other event, so a tap never sees what the user types.

#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <stdint.h>

typedef bool (*nf_media_key_handler)(int64_t data1, uint64_t flags);

// g_handler belongs to the tap thread. g_tap is also read by
// nf_media_keys_enabled and g_loop by nf_media_keys_stop on other threads, so
// both are atomic. A stopped tap is invalidated but never released, so a
// caller that loaded g_tap just before stop still holds a live port, which
// then reports disabled.
static _Atomic CFMachPortRef g_tap = NULL;
static _Atomic CFRunLoopRef g_loop = NULL;
static nf_media_key_handler g_handler = NULL;

// NSEventTypeSystemDefined and its media-key subtype.
static const CGEventType kSystemDefined = 14;
static const short kMediaKeySubtype = 8;

static CGEventRef nf_tap_callback(CGEventTapProxy proxy, CGEventType type, CGEventRef event,
                                  void *info) {
    (void)proxy;
    (void)info;
    if (type == kCGEventTapDisabledByTimeout || type == kCGEventTapDisabledByUserInput) {
        if (g_tap) CGEventTapEnable(g_tap, true);
        return event;
    }
    if (type != kSystemDefined || !g_handler) return event;
    @autoreleasepool {
        NSEvent *ns = [NSEvent eventWithCGEvent:event];
        if (ns == nil || ns.subtype != kMediaKeySubtype) return event;
        if (g_handler((int64_t)ns.data1, (uint64_t)CGEventGetFlags(event))) return NULL;
    }
    return event;
}

bool nf_ax_trusted(bool prompt) {
    NSDictionary *options = @{(__bridge NSString *)kAXTrustedCheckOptionPrompt : @(prompt)};
    return AXIsProcessTrustedWithOptions((__bridge CFDictionaryRef)options);
}

bool nf_listen_trusted(bool prompt) {
    return prompt ? CGRequestListenEventAccess() : CGPreflightListenEventAccess();
}

// Create the tap on the calling thread's run loop. A tap that only listens
// cannot swallow a key. Returns 0 on success.
int nf_media_keys_create(nf_media_key_handler handler, bool listen) {
    if (g_tap) return -2;
    g_handler = handler;
    CGEventMask mask = CGEventMaskBit(kSystemDefined);
    // HID level first: a session-level tap still lets macOS change the volume and
    // show its own HUD. Session level is the fallback, and enough to listen.
    CFMachPortRef tap = listen ? CGEventTapCreate(kCGSessionEventTap, kCGTailAppendEventTap,
                                                  kCGEventTapOptionListenOnly, mask,
                                                  nf_tap_callback, NULL)
                               : CGEventTapCreate(kCGHIDEventTap, kCGHeadInsertEventTap,
                                                  kCGEventTapOptionDefault, mask,
                                                  nf_tap_callback, NULL);
    if (!tap && !listen) {
        tap = CGEventTapCreate(kCGSessionEventTap, kCGHeadInsertEventTap,
                               kCGEventTapOptionDefault, mask, nf_tap_callback, NULL);
    }
    if (!tap) return -1;
    CFRunLoopSourceRef source = CFMachPortCreateRunLoopSource(kCFAllocatorDefault, tap, 0);
    if (!source) {
        CFMachPortInvalidate(tap);
        CFRelease(tap);
        return -1;
    }
    g_loop = (CFRunLoopRef)CFRetain(CFRunLoopGetCurrent());
    CFRunLoopAddSource(g_loop, source, kCFRunLoopCommonModes);
    CFRelease(source);
    g_tap = tap;
    CGEventTapEnable(tap, true);
    return 0;
}

// Run the tap thread's loop until nf_media_keys_stop.
void nf_media_keys_run(void) { CFRunLoopRun(); }

// Safe from any thread: the port it loads is never released (see g_tap).
bool nf_media_keys_enabled(void) {
    CFMachPortRef tap = g_tap;
    return tap && CGEventTapIsEnabled(tap);
}

// Tear the tap down on its own thread, then end nf_media_keys_run.
void nf_media_keys_stop(void) {
    CFRunLoopRef loop = g_loop;
    if (!loop) return;
    CFRunLoopPerformBlock(loop, kCFRunLoopCommonModes, ^{
      CFMachPortRef tap = g_tap;
      if (tap) {
          g_tap = NULL;
          CGEventTapEnable(tap, false);
          CFMachPortInvalidate(tap);
          // Deliberately not released: nf_media_keys_enabled may still hold
          // it on another thread. One small object per stop.
      }
      CFRunLoopStop(CFRunLoopGetCurrent());
    });
    CFRunLoopWakeUp(loop);
}

// Release the loop after the tap thread ended.
void nf_media_keys_release(void) {
    if (g_loop) {
        CFRelease(g_loop);
        g_loop = NULL;
    }
}
