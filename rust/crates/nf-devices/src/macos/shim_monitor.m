// Device-change listeners for Core Audio.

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


static NFDeviceEventFn g_device_event = NULL;
static void *g_device_event_context = NULL;
static AudioObjectPropertyAddress g_listener_addresses[3];
static uint32_t g_listener_count = 0;


static OSStatus device_listener(AudioObjectID object, UInt32 count,
                                const AudioObjectPropertyAddress addresses[], void *client_data) {
    (void)object;
    (void)client_data;
    bool seen[3] = {false, false, false};
    for (UInt32 index = 0; index < count; index++) {
        uint32_t kind = 0;
        if (addresses[index].mSelector == kAudioHardwarePropertyDefaultOutputDevice) {
            kind = 1;
        } else if (addresses[index].mSelector == kAudioHardwarePropertyDefaultInputDevice) {
            kind = 2;
        } else {
            kind = 0;
        }
        if (!seen[kind]) {
            seen[kind] = true;
            if (g_device_event) {
                g_device_event(kind, g_device_event_context);
            }
        }
    }
    return noErr;
}

int nf_devices_monitor_start(NFDeviceEventFn callback, void *context, char *err, size_t err_len) {
    if (!callback) {
        nf_dev_set_error(err, err_len, "null callback");
        return 5;
    }
    if (g_device_event) {
        nf_dev_set_error(err, err_len, "a device monitor is already running");
        return 1;
    }
    g_device_event = callback;
    g_device_event_context = context;
    g_listener_count = 0;

    g_listener_addresses[0] = (AudioObjectPropertyAddress){
        kAudioHardwarePropertyDevices,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain,
    };
    g_listener_addresses[1] = (AudioObjectPropertyAddress){
        kAudioHardwarePropertyDefaultOutputDevice,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain,
    };
    g_listener_addresses[2] = (AudioObjectPropertyAddress){
        kAudioHardwarePropertyDefaultInputDevice,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain,
    };

    for (uint32_t index = 0; index < 3; index++) {
        OSStatus status = AudioObjectAddPropertyListener(
            kAudioObjectSystemObject, &g_listener_addresses[index], device_listener, NULL);
        if (status != noErr) {
            for (uint32_t remove = 0; remove < g_listener_count; remove++) {
                AudioObjectRemovePropertyListener(kAudioObjectSystemObject,
                                                  &g_listener_addresses[remove], device_listener,
                                                  NULL);
            }
            g_listener_count = 0;
            g_device_event = NULL;
            g_device_event_context = NULL;
            nf_dev_set_error(err, err_len, "cannot register Core Audio device listeners");
            return 1;
        }
        g_listener_count++;
    }
    return 0;
}

void nf_devices_monitor_stop(void) {
    for (uint32_t index = 0; index < g_listener_count; index++) {
        AudioObjectRemovePropertyListener(kAudioObjectSystemObject, &g_listener_addresses[index],
                                          device_listener, NULL);
    }
    g_listener_count = 0;
    g_device_event = NULL;
    g_device_event_context = NULL;
}
