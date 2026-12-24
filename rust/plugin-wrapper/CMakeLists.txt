# Neutrafi Monitor Correction — VST3 and AUv2 wrappers.
#
# The plugin itself is a CLAP built with nice-plug (see rust/crates/nf-plugin).
# This project only wraps that already-built .clap:
#
#   CLAP (nice-plug, ISC) -> clap-wrapper (MIT) -> VST3 SDK >= 3.8.0 (MIT) / AudioUnitSDK (Apache-2.0)
#
# That is the stack used by the wrapper build.
# nice-plug's native VST3 exporter is deliberately left off; wrapping the CLAP
# with clap-wrapper keeps one tested wrapper path by choice.
#
# Configure from the repository's rust/ directory:
#
#   cmake -S plugin-wrapper -B target/plugin-wrapper \
#     -DCLAP_BUNDLE="$PWD/target/bundled/Neutrafi Monitor Correction.clap"
#   cmake --build target/plugin-wrapper --config Release
#
# `rust/scripts/build-plugin.sh` does this for you. Set
# CLAP_WRAPPER_DOWNLOAD_DEPENDENCIES=OFF and point VST3_SDK_ROOT /
# AUDIOUNIT_SDK_ROOT at local checkouts to build offline.

cmake_minimum_required(VERSION 3.21)

project(neutrafi-plugin-wrapper LANGUAGES C CXX)

if(APPLE)
    enable_language(OBJC)
    enable_language(OBJCXX)
endif()

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_OSX_DEPLOYMENT_TARGET "11.0" CACHE STRING "Minimum macOS version")
set(CMAKE_LIBRARY_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/bundled")

# Public plugin name. This is also the name of the .clap the wrappers load,
# and it must not contain the VST trademark.
set(CLAP_WRAPPER_OUTPUT_NAME "Neutrafi Monitor Correction" CACHE STRING
    "Name of the .clap and of the wrapped .vst3/.component")

# The .clap produced by `cargo xtask bundle nf-plugin --release`.
set(CLAP_BUNDLE "${CMAKE_CURRENT_SOURCE_DIR}/../target/bundled/Neutrafi Monitor Correction.clap"
    CACHE PATH "Path to the built .clap bundle to wrap")

# Let clap-wrapper fetch the exact SDKs it supports. Its pins are VST3 SDK
# v3.8.0_build_66 (MIT, the first MIT-licensed VST3 SDK release) and
# AudioUnitSDK 1.1.0 (Apache-2.0).
set(CLAP_WRAPPER_DOWNLOAD_DEPENDENCIES ON CACHE BOOL
    "Fetch clap-wrapper's pinned VST3 SDK and AudioUnitSDK")
set(CLAP_WRAPPER_BUILD_AUV2 ON CACHE BOOL "Build the AUv2 wrapper")
set(CLAP_WRAPPER_BUILD_TESTS OFF CACHE BOOL "Do not build clap-wrapper tests")
# The workspace version in rust/Cargo.toml is the product version.
file(STRINGS "${CMAKE_CURRENT_SOURCE_DIR}/../Cargo.toml" CLAP_WRAPPER_BUNDLE_VERSION
    REGEX "^version = \"[0-9.]+\"$")
string(REGEX REPLACE "^version = \"(.*)\"$" "\\1"
    CLAP_WRAPPER_BUNDLE_VERSION "${CLAP_WRAPPER_BUNDLE_VERSION}")
if(NOT CLAP_WRAPPER_BUNDLE_VERSION)
    message(FATAL_ERROR "No workspace version found in rust/Cargo.toml.")
endif()

if(NOT APPLE)
    message(FATAL_ERROR "This project produces macOS VST3/AUv2 bundles; build it on macOS.")
endif()

if(NOT EXISTS "${CLAP_BUNDLE}")
    message(FATAL_ERROR
        "No CLAP bundle at '${CLAP_BUNDLE}'. Build it first with "
        "`cargo xtask bundle nf-plugin --release`, or pass -DCLAP_BUNDLE=/path/to/plugin.clap")
endif()

include(FetchContent)
FetchContent_Declare(
    clap_wrapper
    GIT_REPOSITORY https://github.com/free-audio/clap-wrapper.git
    GIT_TAG 806bba0a5f792e3966b99c1561ab9952d3316d7c # v0.17.0; a tag can be moved
    EXCLUDE_FROM_ALL
)
FetchContent_MakeAvailable(clap_wrapper)

# ---------------------------------------------------------------------------
# VST3
# ---------------------------------------------------------------------------
add_library(neutrafi_monitor_correction_vst3 MODULE)
target_add_vst3_wrapper(
    TARGET neutrafi_monitor_correction_vst3
    OUTPUT_NAME "${CLAP_WRAPPER_OUTPUT_NAME}"
    BUNDLE_IDENTIFIER "com.neutrafi.monitor-correction.vst3"
    BUNDLE_VERSION "${CLAP_WRAPPER_BUNDLE_VERSION}"
    # Stable random TUID (new for Neutrafi; never reuse a legacy id)
    # so sessions survive wrapper rebuilds.
    SINGLE_PLUGIN_TUID "5c5a931807ae36c78b2c9f1a2a7fa12e"
    # Embed the CLAP in Contents/PlugIns so the wrapper is self-contained on
    # macOS. clap-wrapper also searches the standard CLAP directories.
    MACOS_EMBEDDED_CLAP_LOCATION "${CLAP_BUNDLE}"
)

# ---------------------------------------------------------------------------
# AUv2 (effect, not instrument)
# ---------------------------------------------------------------------------
add_library(neutrafi_monitor_correction_auv2 MODULE)
target_add_auv2_wrapper(
    TARGET neutrafi_monitor_correction_auv2
    OUTPUT_NAME "${CLAP_WRAPPER_OUTPUT_NAME}"
    BUNDLE_IDENTIFIER "com.neutrafi.monitor-correction.auv2"
    BUNDLE_VERSION "${CLAP_WRAPPER_BUNDLE_VERSION}"
    MANUFACTURER_NAME "Neutrafi"
    # Four-character codes used by `auval -v aufx mcor Ntrf`.
    MANUFACTURER_CODE "Ntrf"
    SUBTYPE_CODE "mcor"
    INSTRUMENT_TYPE "aufx"
    MACOS_EMBEDDED_CLAP_LOCATION "${CLAP_BUNDLE}"
)

message(STATUS "Neutrafi Monitor Correction wrappers will be written to ${CMAKE_LIBRARY_OUTPUT_DIRECTORY}")
