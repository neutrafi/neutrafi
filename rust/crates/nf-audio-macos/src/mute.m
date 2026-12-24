// The tap that keeps the apps silent while no IOProc of Neutrafi plays them.
//
// The live taps use CATapMutedWhenTapped: macOS mutes an app only while the tap
// is read. This one uses CATapMuted, which mutes without a reader. Nothing ever
// reads it, so it is in no aggregate and records nothing.

#import <Foundation/Foundation.h>
#import <CoreAudio/CoreAudio.h>
#import <CoreAudio/CATapDescription.h>
#import <CoreAudio/AudioHardwareTapping.h>
#include <stdio.h>
#include <unistd.h>
#include "aggregate.h"

static void mute_error(char *err, size_t err_len, const char *message) {
    if (err && err_len > 0) snprintf(err, err_len, "%s", message);
}

int nf_mute_create(const uint32_t *excluded, uint32_t count, uint32_t *tap, char *err, size_t err_len) {
    if (!tap) { mute_error(err, err_len, "invalid arguments"); return -1; }
    @autoreleasepool {
        NSArray<NSNumber *> *heard = nf_tap_exclusions(nf_process_array(excluded, count));
        // Without this process in the list the tap would mute the sound that
        // Neutrafi plays, as a measurement sweep.
        bool own = false;
        for (NSNumber *process in heard) {
            UInt32 pid = 0;
            own = own || (nf_process_pid(process.unsignedIntValue, &pid) == noErr && (pid_t)pid == getpid());
        }
        if (!own) {
            mute_error(err, err_len, "macOS does not list this process");
            return -2;
        }
        CATapDescription *description =
            [[CATapDescription alloc] initStereoGlobalTapButExcludeProcesses:heard];
        description.name = @"Neutrafi Mute Tap";
        description.privateTap = YES;
        description.muteBehavior = CATapMuted;
        description.UUID = [NSUUID UUID];
        AudioObjectID created = kAudioObjectUnknown;
        OSStatus status = AudioHardwareCreateProcessTap(description, &created);
        if (status != noErr || created == kAudioObjectUnknown) {
            char message[64];
            snprintf(message, sizeof(message), "cannot create the tap (status %d)", (int)status);
            mute_error(err, err_len, message);
            return -3;
        }
        *tap = created;
    }
    return 0;
}

int nf_mute_destroy(uint32_t tap) {
    return (int)AudioHardwareDestroyProcessTap(tap);
}
