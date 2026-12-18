// Menu-bar appearance for the colour tray glyph, and the status button's press
// action for assistive tech. Main thread only.
//
// The menu bar can be dark while the app is light (a dark wallpaper in light
// mode), so the glyph follows the status item button's own effective
// appearance, observed with KVO, not the app's.

#import <AppKit/AppKit.h>

typedef void (*NFAppearanceCallback)(bool dark);

static bool nf_is_dark(NSAppearance *appearance) {
    NSAppearanceName best = [appearance bestMatchFromAppearancesWithNames:@[
        NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
        NSAppearanceNameVibrantLight, NSAppearanceNameVibrantDark
    ]];
    return [best isEqualToString:NSAppearanceNameDarkAqua] ||
           [best isEqualToString:NSAppearanceNameVibrantDark];
}

@interface NFAppearanceObserver : NSObject
@property(nonatomic, assign) NFAppearanceCallback callback;
@end

@implementation NFAppearanceObserver
- (void)observeValueForKeyPath:(NSString *)keyPath
                      ofObject:(id)object
                        change:(NSDictionary *)change
                       context:(void *)context {
    self.callback(nf_is_dark(((NSView *)object).effectiveAppearance));
}
@end

// Lives as long as the app, like the tray icon it watches.
static NFAppearanceObserver *observer;

// Watch the status item's button; returns whether its bar is dark now.
bool nf_tray_watch_appearance(void *status_item, NFAppearanceCallback callback) {
    NSStatusBarButton *button = ((__bridge NSStatusItem *)status_item).button;
    if (button == nil || observer != nil) return false;
    observer = [NFAppearanceObserver new];
    observer.callback = callback;
    [button addObserver:observer forKeyPath:@"effectiveAppearance" options:0 context:NULL];
    return nf_is_dark(button.effectiveAppearance);
}

typedef void (*NFTrayPressCallback)(void);

@interface NFTrayPressTarget : NSObject
@property(nonatomic, assign) NFTrayPressCallback callback;
- (void)press:(id)sender;
@end

@implementation NFTrayPressTarget
- (void)press:(id)sender {
    self.callback();
}
@end

// Lives as long as the app: a control holds its target weakly.
static NFTrayPressTarget *presser;

// Assistive tech presses the status button and sends its action; tray-icon's
// mouse view covers the button, so mouse clicks never reach this action.
void nf_tray_accept_press(void *status_item, NFTrayPressCallback callback) {
    NSStatusBarButton *button = ((__bridge NSStatusItem *)status_item).button;
    if (button == nil || presser != nil) return;
    presser = [NFTrayPressTarget new];
    presser.callback = callback;
    button.target = presser;
    button.action = @selector(press:);
    button.accessibilityLabel = @"Neutrafi";
}
