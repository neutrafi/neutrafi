// Main-window title bar preferences on macOS: the native system title bar, or
// the transparent overlay with the real traffic lights placed on the left or
// right of the app header. Main thread only.

#import <AppKit/AppKit.h>
#include <dispatch/dispatch.h>
#include <math.h>
#include <stdbool.h>

static const CGFloat kTrafficInsetX = 20.0;
static const CGFloat kTrafficInsetY = 35.0;

static NSWindow *g_window = nil;
static bool g_system = false;
static bool g_right = false;
static bool g_observers = false;
static bool g_reapply_scheduled = false;
static bool g_original_opaque = true;
static NSColor *g_original_background = nil;
static id g_theme_observer = nil;

static void nf_place_buttons(NSWindow *window, bool right) {
    NSButton *close = [window standardWindowButton:NSWindowCloseButton];
    NSButton *mini = [window standardWindowButton:NSWindowMiniaturizeButton];
    NSButton *zoom = [window standardWindowButton:NSWindowZoomButton];
    if (close == nil || mini == nil || zoom == nil) return;

    NSView *container = close.superview.superview;
    if (container == nil) return;

    // Keep the titlebar container at the height of the app header, as the
    // overlay style does by default, so the buttons sit inside the header.
    CGFloat height = close.frame.size.height + kTrafficInsetY;
    NSRect containerFrame = container.frame;
    containerFrame.size.height = height;
    containerFrame.origin.y = window.frame.size.height - height;
    [container setFrame:containerFrame];

    NSRect closeWindow = [close convertRect:close.bounds toView:nil];
    NSRect miniWindow = [mini convertRect:mini.bounds toView:nil];
    CGFloat gap = fabs(miniWindow.origin.x - closeWindow.origin.x);
    if (gap <= 0.0) gap = 20.0;

    CGFloat width = window.frame.size.width;
    CGFloat buttonWidth = closeWindow.size.width;

    NSArray<NSButton *> *ordered = right
        ? @[ zoom, mini, close ]
        : @[ close, mini, zoom ];

    for (NSUInteger index = 0; index < ordered.count; index += 1) {
        NSButton *button = ordered[index];
        CGFloat x = right
            ? width - kTrafficInsetX - buttonWidth - (2 - (CGFloat)index) * gap
            : kTrafficInsetX + (CGFloat)index * gap;
        NSPoint origin = [button.superview convertPoint:NSMakePoint(x, 0) fromView:nil];
        NSRect frame = button.frame;
        frame.origin.x = origin.x;
        [button setFrame:frame];
    }
}

static void nf_place_buttons_for_state(void) {
    if (g_window == nil || g_system) return;
    if ((g_window.styleMask & NSWindowStyleMaskFullScreen) != 0) return;
    nf_place_buttons(g_window, g_right);
}

static void nf_configure_style(NSWindow *window, bool system) {
    NSWindowStyleMask mask = window.styleMask;
    if (system) {
        mask &= ~NSWindowStyleMaskFullSizeContentView;
    } else {
        mask |= NSWindowStyleMaskFullSizeContentView;
    }
    if (window.styleMask != mask) {
        [window setStyleMask:mask];
        if (window.contentView != nil) {
            [window makeFirstResponder:window.contentView];
        }
    }
    if (system) {
        window.titleVisibility = NSWindowTitleVisible;
        window.titlebarAppearsTransparent = NO;
        // The window starts non-opaque with a clear background for the overlay
        // glass; a normal system title bar needs an opaque window and a drawn
        // window background.
        window.opaque = YES;
        window.backgroundColor = [NSColor windowBackgroundColor];
    } else {
        window.titleVisibility = NSWindowTitleHidden;
        window.titlebarAppearsTransparent = YES;
        window.opaque = g_original_opaque;
        if (g_original_background != nil) {
            window.backgroundColor = g_original_background;
        }
    }
}

static void nf_reapply_soon(void) {
    if (g_reapply_scheduled) return;
    g_reapply_scheduled = true;
    dispatch_async(dispatch_get_main_queue(), ^{
      g_reapply_scheduled = false;
      nf_place_buttons_for_state();
    });
}

static void nf_reapply(void) {
    nf_place_buttons_for_state();
    nf_reapply_soon();
}

@interface NFWindowChromeObserver : NSObject
- (void)windowChanged:(NSNotification *)notification;
@end

@implementation NFWindowChromeObserver
- (void)windowChanged:(NSNotification *)notification {
    (void)notification;
    nf_reapply();
}
@end

static NFWindowChromeObserver *g_observer = nil;

static void nf_install_observers(NSWindow *window) {
    if (g_observers) return;
    g_observer = [NFWindowChromeObserver new];
    NSNotificationCenter *center = [NSNotificationCenter defaultCenter];
    NSArray<NSNotificationName> *names = @[
        NSWindowDidResizeNotification,
        NSWindowDidEndLiveResizeNotification,
        NSWindowDidMoveNotification,
        NSWindowDidChangeScreenNotification,
        NSWindowDidChangeBackingPropertiesNotification,
        NSWindowDidEnterFullScreenNotification,
        NSWindowDidExitFullScreenNotification,
        NSWindowDidDeminiaturizeNotification,
    ];
    for (NSNotificationName name in names) {
        [center addObserver:g_observer
                   selector:@selector(windowChanged:)
                       name:name
                     object:window];
    }
    [center addObserver:g_observer
               selector:@selector(windowChanged:)
                   name:NSApplicationDidChangeScreenParametersNotification
                 object:nil];
    g_theme_observer = [[NSDistributedNotificationCenter defaultCenter]
        addObserverForName:@"AppleInterfaceThemeChangedNotification"
                    object:nil
                     queue:[NSOperationQueue mainQueue]
                usingBlock:^(NSNotification *note) {
                  (void)note;
                  nf_reapply();
                }];
    g_observers = true;
}

bool nf_window_chrome_is_main(void) { return [NSThread isMainThread] != NO; }

void nf_window_chrome_apply(void *pointer, bool system_title_bar, bool buttons_right) {
    void (^apply)(void) = ^{
      @autoreleasepool {
          NSWindow *window = (__bridge NSWindow *)pointer;
          if (window == nil) return;
          if (g_window == nil) {
              g_original_opaque = window.isOpaque;
              g_original_background = window.backgroundColor;
          }
          g_window = window;
          g_system = system_title_bar;
          g_right = buttons_right;
          nf_install_observers(window);
          nf_configure_style(window, system_title_bar);
          nf_place_buttons_for_state();
          nf_reapply_soon();
      }
    };
    if ([NSThread isMainThread]) {
        apply();
    } else {
        dispatch_sync(dispatch_get_main_queue(), apply);
    }
}
