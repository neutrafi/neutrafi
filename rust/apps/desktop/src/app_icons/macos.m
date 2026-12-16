// App icon rendering for the desktop rows. AppKit lookup and image drawing
// stay on the main thread; Rust owns the bundle-id shortening and base64.

#import <AppKit/AppKit.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

// The largest row icon, 40 pt, on a Retina display.
static const NSInteger kPixels = 80;

uint8_t *nf_app_icon_png(const char *bundle_id, size_t *out_len) {
    if (out_len) *out_len = 0;
    if (!bundle_id) return NULL;
    uint8_t *result = NULL;
    @autoreleasepool {
        NSString *bundle = [NSString stringWithUTF8String:bundle_id];
        if (bundle == nil) return NULL;
        NSURL *url = [[NSWorkspace sharedWorkspace] URLForApplicationWithBundleIdentifier:bundle];
        if (url == nil || url.path == nil) return NULL;
        NSImage *icon = [[NSWorkspace sharedWorkspace] iconForFile:url.path];
        if (icon == nil) return NULL;
        NSBitmapImageRep *rep = [[NSBitmapImageRep alloc]
            initWithBitmapDataPlanes:NULL
                          pixelsWide:kPixels
                          pixelsHigh:kPixels
                           bitsPerSample:8
                         samplesPerPixel:4
                                hasAlpha:YES
                                isPlanar:NO
                          colorSpaceName:NSCalibratedRGBColorSpace
                             bitmapFormat:0
                              bytesPerRow:0
                             bitsPerPixel:0];
        if (rep == nil || rep.bitmapData == NULL) return NULL;
        memset(rep.bitmapData, 0, rep.bytesPerRow * rep.pixelsHigh);
        [NSGraphicsContext saveGraphicsState];
        NSGraphicsContext *context =
            [NSGraphicsContext graphicsContextWithBitmapImageRep:rep];
        if (context == nil) {
            [NSGraphicsContext restoreGraphicsState];
            return NULL;
        }
        [NSGraphicsContext setCurrentContext:context];
        [icon drawInRect:NSMakeRect(0, 0, kPixels, kPixels)
                fromRect:NSZeroRect
               operation:NSCompositingOperationSourceOver
                fraction:1.0];
        [NSGraphicsContext restoreGraphicsState];
        NSData *png = [rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
        if (png != nil && png.length > 0) {
            result = malloc(png.length);
            if (result != NULL) {
                memcpy(result, png.bytes, png.length);
                if (out_len) *out_len = png.length;
            }
        }
    }
    return result;
}

void nf_app_icon_free(void *pointer) {
    free(pointer);
}
