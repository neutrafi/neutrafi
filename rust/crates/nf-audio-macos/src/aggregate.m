#import <CoreAudio/AudioHardware.h>
#include <stdlib.h>
#include <unistd.h>
#include "aggregate.h"
#include "live_private.h"
#include "measurement_private.h"

static NSDictionary *combined_parts(AudioObjectID device) {
    AudioObjectPropertyAddress address = {
        kAudioObjectPropertyClass, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain
    };
    AudioClassID class = 0;
    UInt32 size = sizeof(class);
    if (AudioObjectGetPropertyData(device, &address, 0, NULL, &size, &class) != noErr ||
        class != kAudioAggregateDeviceClassID) {
        return nil;
    }
    address.mSelector = kAudioAggregateDevicePropertyComposition;
    CFDictionaryRef composition = NULL;
    size = sizeof(composition);
    if (AudioObjectGetPropertyData(device, &address, 0, NULL, &size, &composition) != noErr ||
        !composition) {
        return nil;
    }
    return (__bridge_transfer NSDictionary *)composition;
}

NSDictionary *nf_aggregate_around(AudioObjectID device, NSString *uid) {
    NSDictionary *combined = combined_parts(device);
    NSArray *parts = combined[@kAudioAggregateDeviceSubDeviceListKey];
    if (![parts isKindOfClass:[NSArray class]] || parts.count == 0) {
        return @{
            @kAudioAggregateDeviceSubDeviceListKey: @[@{@kAudioSubDeviceUIDKey: uid}],
            @kAudioAggregateDeviceMainSubDeviceKey: uid,
            @kAudioAggregateDeviceIsStackedKey: @NO,
        };
    }
    return @{
        @kAudioAggregateDeviceSubDeviceListKey: parts,
        @kAudioAggregateDeviceMainSubDeviceKey:
            combined[@kAudioAggregateDeviceMainSubDeviceKey] ?: parts[0][@kAudioSubDeviceUIDKey],
        @kAudioAggregateDeviceIsStackedKey: combined[@kAudioAggregateDeviceIsStackedKey] ?: @NO,
    };
}

NSArray<NSString *> *nf_aggregate_uids(NSDictionary *aggregate) {
    return [aggregate[@kAudioAggregateDeviceSubDeviceListKey] valueForKey:@kAudioSubDeviceUIDKey];
}

OSStatus nf_process_pid(AudioObjectID process, UInt32 *pid) {
    AudioObjectPropertyAddress address = {
        kAudioProcessPropertyPID, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain
    };
    UInt32 size = sizeof(UInt32);
    return AudioObjectGetPropertyData(process, &address, 0, NULL, &size, pid);
}

NSArray<NSNumber *> *nf_tap_exclusions(NSArray<NSNumber *> *excluded) {
    NSMutableArray<NSNumber *> *all = [NSMutableArray arrayWithArray:excluded];
    UInt32 size = 0;
    if (AudioObjectGetPropertyDataSize(kAudioObjectSystemObject, &nf_live_process_list_address, 0, NULL,
                                       &size) != noErr ||
        size == 0 || size % sizeof(AudioObjectID) != 0) {
        return all;
    }
    AudioObjectID *processes = (AudioObjectID *)malloc(size);
    if (!processes) return all;
    UInt32 count = size / (UInt32)sizeof(AudioObjectID);
    if (AudioObjectGetPropertyData(kAudioObjectSystemObject, &nf_live_process_list_address, 0, NULL, &size,
                                   processes) == noErr) {
        pid_t self = getpid();
        for (UInt32 index = 0; index < count; index++) {
            AudioObjectID process = processes[index];
            UInt32 pid = 0;
            if (nf_process_pid(process, &pid) == noErr && (pid_t)pid == self) {
                NSNumber *object = @(process);
                if (![all containsObject:object]) {
                    [all addObject:object];
                }
            }
        }
    }
    free(processes);
    return all;
}

NSArray<NSNumber *> *nf_process_array(const uint32_t *objects, uint32_t count) {
    NSMutableArray<NSNumber *> *processes = [NSMutableArray arrayWithCapacity:count];
    for (uint32_t index = 0; objects && index < count; index++) {
        if (objects[index] != 0) [processes addObject:@(objects[index])];
    }
    return processes;
}

void nf_copy_buffer_frames(AudioObjectID output, AudioObjectID aggregate) {
    UInt32 wanted = nf_measure_buffer_frame_size(output);
    if (wanted == 0 || wanted > NF_MEASURE_MAX_FRAMES) return;
    AudioObjectPropertyAddress address = {
        kAudioDevicePropertyBufferFrameSize, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain
    };
    if (AudioObjectSetPropertyData(aggregate, &address, 0, NULL, sizeof(wanted), &wanted) != noErr) return;
    for (int attempt = 0; attempt < 25; attempt++) {
        if (nf_measure_buffer_frame_size(aggregate) == wanted) return;
        usleep(20 * 1000);
    }
}

void nf_wait_for_call(const atomic_bool *called) {
    for (int attempt = 0; attempt < 400 && !atomic_load(called); attempt++) {
        usleep(5 * 1000);
    }
}
