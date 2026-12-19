// Per-process listing and exclusion support for Core Audio taps.

#import <AppKit/AppKit.h>
#import <AudioToolbox/AudioHardwareService.h>
#import <CoreAudio/AudioHardware.h>
#import <CoreAudio/CoreAudio.h>
#import <Foundation/Foundation.h>

#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "shim_private.h"


bool nf_devices_process_listing_supported(void) {
    if (@available(macOS 14.4, *)) {
        return true;
    }
    return false;
}

bool nf_devices_exclusion_supported(void) {
    // Excluding a process needs both the process object list and a process
    // tap description, so it shares the same floor as listing. The Rust side
    // only advertises exclusions when this is true.
    if (@available(macOS 14.4, *)) {
        return true;
    }
    return false;
}

int nf_devices_list_processes(NFProcessInfo *out, uint32_t capacity, uint32_t *count, char *err,
                              size_t err_len) {
    if (!out || !count) {
        nf_dev_set_error(err, err_len, "null output buffer");
        return 5;
    }
    if (@available(macOS 14.4, *)) {
        @autoreleasepool {
            AudioObjectPropertyAddress address = {
                kAudioHardwarePropertyProcessObjectList,
                kAudioObjectPropertyScopeGlobal,
                kAudioObjectPropertyElementMain,
            };
            UInt32 size = 0;
            OSStatus status = AudioObjectGetPropertyDataSize(kAudioObjectSystemObject, &address, 0,
                                                             NULL, &size);
            if (status != noErr) {
                nf_dev_set_error(err, err_len, "cannot read the Core Audio process list");
                return 1;
            }
            const uint32_t total = size / (UInt32)sizeof(AudioObjectID);
            *count = total;
            if (total > capacity) {
                return 0;
            }
            if (total == 0) {
                return 0;
            }
            AudioObjectID *processes = (AudioObjectID *)malloc(size);
            if (!processes) {
                nf_dev_set_error(err, err_len, "out of memory");
                return 1;
            }
            status = AudioObjectGetPropertyData(kAudioObjectSystemObject, &address, 0, NULL, &size,
                                                processes);
            if (status != noErr) {
                free(processes);
                nf_dev_set_error(err, err_len, "cannot read the Core Audio process list");
                return 1;
            }
            uint32_t written = 0;
            for (uint32_t index = 0; index < total; index++) {
                AudioObjectID process = processes[index];
                CFStringRef bundle = NULL;
                if (nf_dev_get_cfstring(process, kAudioProcessPropertyBundleID,
                                 kAudioObjectPropertyScopeGlobal, &bundle) != noErr ||
                    !bundle) {
                    continue;
                }
                NSString *bundle_string = (__bridge_transfer NSString *)bundle;
                const char *bundle_id = bundle_string.UTF8String;
                if (!bundle_id || bundle_id[0] == '\0') {
                    continue;
                }

                NFProcessInfo info;
                memset(&info, 0, sizeof(info));
                info.object_id = (uint32_t)process;
                strlcpy(info.bundle_id, bundle_id, sizeof(info.bundle_id));

                UInt32 pid = 0;
                if (nf_dev_get_uint32(process, kAudioProcessPropertyPID, kAudioObjectPropertyScopeGlobal,
                               &pid) == noErr) {
                    info.pid = (int32_t)pid;
                }
                UInt32 running_output = 0;
                UInt32 running_input = 0;
                nf_dev_get_uint32(process, kAudioProcessPropertyIsRunningOutput,
                           kAudioObjectPropertyScopeGlobal, &running_output);
                nf_dev_get_uint32(process, kAudioProcessPropertyIsRunningInput,
                           kAudioObjectPropertyScopeGlobal, &running_input);
                info.running_output = running_output ? 1 : 0;
                info.running_input = running_input ? 1 : 0;

                NSRunningApplication *application =
                    [NSRunningApplication runningApplicationWithProcessIdentifier:(pid_t)pid];
                NSString *localized = application.localizedName;
                if (localized.length > 0) {
                    strlcpy(info.name, localized.UTF8String, sizeof(info.name));
                } else {
                    strlcpy(info.name, bundle_id, sizeof(info.name));
                }

                out[written++] = info;
            }
            free(processes);
            *count = written;
            return 0;
        }
    }
    nf_dev_set_error(err, err_len, "process audio objects require macOS 14.4 or newer");
    return 2;
}
