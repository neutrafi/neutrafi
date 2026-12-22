// The name people gave their Mac in System Settings. The host name is a
// shortened form of it, such as "Annas-MacBook-Air-2.local".

#import <SystemConfiguration/SystemConfiguration.h>
#include <stdbool.h>

// Writes the name as UTF-8 with a closing NUL. Returns whether it did.
bool nf_computer_name(char *out, CFIndex length) {
    CFStringRef name = SCDynamicStoreCopyComputerName(NULL, NULL);
    if (name == NULL) return false;
    bool written = CFStringGetCString(name, out, length, kCFStringEncodingUTF8);
    CFRelease(name);
    return written;
}
