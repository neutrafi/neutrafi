// Process-list and HAL overload listeners for the live tap. Callbacks run on
// HAL notification threads, not the IOProc, and only touch atomics or the
// registered callback.

#import <Foundation/Foundation.h>
#import <CoreAudio/CoreAudio.h>
#include <stddef.h>
#include "live_private.h"

extern void nf_dropout_note_overload(void);

typedef void (*NFLiveProcessListFn)(void *ctx);

static NFLiveProcessListFn g_process_list_callback = NULL;
static void *g_process_list_context = NULL;

// Property address of the process list, shared with the live tap code in live.m.
AudioObjectPropertyAddress nf_live_process_list_address = {
    kAudioHardwarePropertyProcessObjectList,
    kAudioObjectPropertyScopeGlobal,
    kAudioObjectPropertyElementMain
};

static const AudioObjectPropertyAddress g_overload_address = {
    kAudioDeviceProcessorOverload,
    kAudioObjectPropertyScopeGlobal,
    kAudioObjectPropertyElementMain
};

// HAL notification thread, not the IOProc: one atomic increment in Rust.
static OSStatus overload_listener(AudioObjectID object,
                                  UInt32 count,
                                  const AudioObjectPropertyAddress addresses[],
                                  void *client_data) {
    (void)object; (void)count; (void)addresses; (void)client_data;
    nf_dropout_note_overload();
    return noErr;
}

// Count processor overloads of a device Neutrafi drives. Shared with group.m.
// A failed add only loses the count; audio is unaffected.
void nf_dropout_watch_device(AudioObjectID device) {
    if (device == kAudioObjectUnknown) return;
    AudioObjectAddPropertyListener(device, &g_overload_address, overload_listener, NULL);
}

void nf_dropout_unwatch_device(AudioObjectID device) {
    if (device == kAudioObjectUnknown) return;
    AudioObjectRemovePropertyListener(device, &g_overload_address, overload_listener, NULL);
}

static OSStatus process_list_listener(AudioObjectID object,
                                      UInt32 count,
                                      const AudioObjectPropertyAddress addresses[],
                                      void *client_data) {
    (void)object; (void)count; (void)addresses; (void)client_data;
    NFLiveProcessListFn callback = g_process_list_callback;
    if (callback) {
        callback(g_process_list_context);
    }
    return noErr;
}

int nf_live_process_listener_start(NFLiveProcessListFn callback,
                                   void *ctx,
                                   char *err,
                                   size_t err_len) {
    if (@available(macOS 14.4, *)) {
        if (g_process_list_callback) {
            nf_live_set_error(err, err_len, "a process listener is already running");
            return -1;
        }
        // The callback context is intentionally a plain pointer owned by the
        // caller; the Rust watcher leaks it if a HAL callback may still be in
        // flight, exactly like the device monitor.
        OSStatus status = AudioObjectAddPropertyListener(
            kAudioObjectSystemObject, &nf_live_process_list_address, process_list_listener, NULL);
        if (status != noErr) {
            nf_live_set_error(err, err_len, "cannot listen for process changes");
            return -2;
        }
        g_process_list_context = ctx;
        g_process_list_callback = callback;
        return 0;
    }
    nf_live_set_error(err, err_len, "process changes require macOS 14.4 or newer");
    return -2;
}

void nf_live_process_listener_stop(void) {
    if (!g_process_list_callback) {
        return;
    }
    AudioObjectRemovePropertyListener(
        kAudioObjectSystemObject, &nf_live_process_list_address, process_list_listener, NULL);
    g_process_list_callback = NULL;
    g_process_list_context = NULL;
}
