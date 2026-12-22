// Device-change listeners for Core Audio.

#import <AppKit/AppKit.h>
#import <AudioToolbox/AudioHardwareService.h>
#import <CoreAudio/AudioHardware.h>
#import <CoreAudio/CoreAudio.h>
#import <Foundation/Foundation.h>

#include <pthread.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "shim_private.h"


static NFDeviceEventFn g_device_event = NULL;
static void *g_device_event_context = NULL;
#define NF_SYSTEM_LISTENERS 4
static AudioObjectPropertyAddress g_listener_addresses[NF_SYSTEM_LISTENERS];
static uint32_t g_listener_count = 0;

// The default-output callback, the Core Audio volume callback and stop can
// run at the same time. g_state guards only the callback pointers and is held
// for a few instructions; g_ops serialises moving the volume listeners and is
// never held while calling AudioObjectAdd/RemovePropertyListener for the
// system listeners, and volume callbacks never take g_ops. So a remove that
// waits for a running callback cannot deadlock against that callback.
static pthread_mutex_t g_ops = PTHREAD_MUTEX_INITIALIZER;
static pthread_mutex_t g_state = PTHREAD_MUTEX_INITIALIZER;
static bool g_running = false;
static AudioObjectID g_volume_device = kAudioObjectUnknown;
static AudioObjectPropertyAddress g_volume_addresses[8];
static uint32_t g_volume_count = 0;

static void notify_event(uint32_t kind) {
    pthread_mutex_lock(&g_state);
    NFDeviceEventFn callback = g_device_event;
    void *context = g_device_event_context;
    pthread_mutex_unlock(&g_state);
    if (callback) {
        callback(kind, context);
    }
}

// The properties shim_volume.m reads and writes, plus the per-channel volumes
// that VirtualMainVolume combines, the sample rate and the channels, each only
// when the device has it.
static uint32_t volume_addresses_for(AudioObjectID device, AudioObjectPropertyAddress *out,
                                     uint32_t max) {
    AudioObjectPropertyAddress candidates[] = {
        {kAudioDevicePropertyVolumeScalar, kAudioObjectPropertyScopeOutput,
         kAudioObjectPropertyElementMain},
        {kAudioDevicePropertyVolumeScalar, kAudioObjectPropertyScopeOutput, 1},
        {kAudioDevicePropertyVolumeScalar, kAudioObjectPropertyScopeOutput, 2},
        {kAudioHardwareServiceDeviceProperty_VirtualMainVolume, kAudioObjectPropertyScopeOutput,
         kAudioObjectPropertyElementMain},
        {kAudioDevicePropertyMute, kAudioObjectPropertyScopeOutput,
         kAudioObjectPropertyElementMain},
        {kAudioDevicePropertyNominalSampleRate, kAudioObjectPropertyScopeGlobal,
         kAudioObjectPropertyElementMain},
        {kAudioDevicePropertyStreamConfiguration, kAudioObjectPropertyScopeOutput,
         kAudioObjectPropertyElementMain},
    };
    uint32_t count = 0;
    for (uint32_t index = 0;
         index < sizeof(candidates) / sizeof(candidates[0]) && count < max; index++) {
        if (AudioObjectHasProperty(device, &candidates[index])) {
            out[count++] = candidates[index];
        }
    }
    return count;
}

// The event for a changed property of the output in use. A new sample rate or
// channel count is a device change: the live session must follow it.
uint32_t nf_dev_output_event(AudioObjectPropertySelector selector) {
    return selector == kAudioDevicePropertyNominalSampleRate ||
                   selector == kAudioDevicePropertyStreamConfiguration
               ? 0
               : 3;
}

static OSStatus volume_listener(AudioObjectID object, UInt32 count,
                                const AudioObjectPropertyAddress addresses[], void *client_data) {
    (void)object;
    (void)client_data;
    bool volume = false;
    bool device = false;
    for (UInt32 index = 0; index < count; index++) {
        if (nf_dev_output_event(addresses[index].mSelector) == 0) {
            device = true;
        } else {
            volume = true;
        }
    }
    if (volume) {
        notify_event(3);
    }
    if (device) {
        notify_event(0);
    }
    return noErr;
}

// Caller holds g_ops.
static void remove_volume_listeners_locked(void) {
    if (g_volume_device == kAudioObjectUnknown) {
        return;
    }
    for (uint32_t index = 0; index < g_volume_count; index++) {
        // A device that is already gone returns an error; the monitor keeps
        // running because nothing is left to listen to on it.
        AudioObjectRemovePropertyListener(g_volume_device, &g_volume_addresses[index],
                                          volume_listener, NULL);
    }
    g_volume_device = kAudioObjectUnknown;
    g_volume_count = 0;
}

// Caller holds g_ops.
static void attach_volume_listeners_locked(AudioObjectID device) {
    if (device == kAudioObjectUnknown) {
        return;
    }
    AudioObjectPropertyAddress addresses[8];
    uint32_t count = volume_addresses_for(device, addresses, 8);
    g_volume_device = device;
    g_volume_count = 0;
    for (uint32_t index = 0; index < count; index++) {
        // One property that refuses a listener must not silence the others.
        if (AudioObjectAddPropertyListener(device, &addresses[index], volume_listener, NULL) ==
            noErr) {
            g_volume_addresses[g_volume_count++] = addresses[index];
        }
    }
}

// Caller holds g_ops.
static void refresh_volume_device_locked(void) {
    remove_volume_listeners_locked();
    AudioObjectPropertyAddress address = {
        kAudioHardwarePropertyDefaultOutputDevice,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain,
    };
    AudioObjectID device = kAudioObjectUnknown;
    UInt32 size = sizeof(AudioObjectID);
    if (AudioObjectGetPropertyData(kAudioObjectSystemObject, &address, 0, NULL, &size, &device) ==
            noErr &&
        device != kAudioObjectUnknown) {
        attach_volume_listeners_locked(device);
    }
}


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
        // Move the volume listeners before reporting the new default. After a
        // restart of the audio service every device has a new id.
        if (kind == 1 ||
            addresses[index].mSelector == kAudioHardwarePropertyServiceRestarted) {
            pthread_mutex_lock(&g_ops);
            if (g_running) {
                refresh_volume_device_locked();
            }
            pthread_mutex_unlock(&g_ops);
        }
        if (seen[kind]) {
            continue;
        }
        seen[kind] = true;
        notify_event(kind);
    }
    return noErr;
}

int nf_devices_monitor_start(NFDeviceEventFn callback, void *context, char *err, size_t err_len) {
    if (!callback) {
        nf_dev_set_error(err, err_len, "null callback");
        return 5;
    }
    pthread_mutex_lock(&g_state);
    if (g_device_event) {
        pthread_mutex_unlock(&g_state);
        nf_dev_set_error(err, err_len, "a device monitor is already running");
        return 1;
    }
    g_device_event = callback;
    g_device_event_context = context;
    pthread_mutex_unlock(&g_state);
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

    g_listener_addresses[3] = (AudioObjectPropertyAddress){
        kAudioHardwarePropertyServiceRestarted,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain,
    };

    pthread_mutex_lock(&g_ops);
    g_running = true;
    refresh_volume_device_locked();
    pthread_mutex_unlock(&g_ops);

    for (uint32_t index = 0; index < NF_SYSTEM_LISTENERS; index++) {
        OSStatus status = AudioObjectAddPropertyListener(
            kAudioObjectSystemObject, &g_listener_addresses[index], device_listener, NULL);
        if (status != noErr) {
            for (uint32_t remove = 0; remove < g_listener_count; remove++) {
                AudioObjectRemovePropertyListener(kAudioObjectSystemObject,
                                                  &g_listener_addresses[remove], device_listener,
                                                  NULL);
            }
            g_listener_count = 0;
            pthread_mutex_lock(&g_ops);
            remove_volume_listeners_locked();
            g_running = false;
            pthread_mutex_unlock(&g_ops);
            pthread_mutex_lock(&g_state);
            g_device_event = NULL;
            g_device_event_context = NULL;
            pthread_mutex_unlock(&g_state);
            nf_dev_set_error(err, err_len, "cannot register Core Audio device listeners");
            return 1;
        }
        g_listener_count++;
    }
    return 0;
}

void nf_devices_monitor_stop(void) {
    // Remove the system listeners without g_ops: a default-output callback
    // already in flight may hold g_ops, and removal waits for that callback to
    // finish, which does not need stop. Then take g_ops to remove the volume
    // listeners. A volume callback only takes g_state, so that removal cannot
    // deadlock on the callback either.
    for (uint32_t index = 0; index < g_listener_count; index++) {
        AudioObjectRemovePropertyListener(kAudioObjectSystemObject, &g_listener_addresses[index],
                                          device_listener, NULL);
    }
    g_listener_count = 0;
    pthread_mutex_lock(&g_ops);
    remove_volume_listeners_locked();
    g_running = false;
    pthread_mutex_unlock(&g_ops);
    pthread_mutex_lock(&g_state);
    g_device_event = NULL;
    g_device_event_context = NULL;
    pthread_mutex_unlock(&g_state);
}
