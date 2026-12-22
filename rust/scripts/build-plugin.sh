#!/usr/bin/env bash
# Build the Neutrafi Monitor Correction CLAP and wrap it as VST3 + AUv2.
#
# Layout after a successful run (relative to rust/):
#   target/bundled/Neutrafi Monitor Correction.clap
#   target/plugin-wrapper/bundled/Neutrafi Monitor Correction.vst3
#   target/plugin-wrapper/bundled/Neutrafi Monitor Correction.component
#
# Requirements: Rust, macOS with Xcode/Command Line Tools, CMake >= 3.21 and
# network access for the pinned clap-wrapper / VST3 SDK / AudioUnitSDK
# downloads. Set CMAKE_BIN=/path/to/cmake if CMake is not on PATH.
#
# Usage:
#   rust/scripts/build-plugin.sh                 build, sign, print paths
#   rust/scripts/build-plugin.sh --install       also copy into ~/Library/Audio/Plug-Ins
#   rust/scripts/build-plugin.sh --auval         install the AU temporarily and run auval
#   rust/scripts/build-plugin.sh --help

set -euo pipefail

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
rust_root="$(cd "${script_dir}/.." && pwd)"
cd "${rust_root}"

plugin_name="Neutrafi Monitor Correction"
clap_bundle="${rust_root}/target/bundled/${plugin_name}.clap"
wrapper_dir="${rust_root}/target/plugin-wrapper"
vst3_bundle="${wrapper_dir}/bundled/${plugin_name}.vst3"
au_bundle="${wrapper_dir}/bundled/${plugin_name}.component"

cmake_bin="${CMAKE_BIN:-cmake}"

run_auval=0
install=0
for arg in "$@"; do
  case "${arg}" in
    --auval) run_auval=1 ;;
    --install) install=1 ;;
    --help|-h)
      sed -n '2,22p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    *)
      echo "unknown argument: ${arg}" >&2
      exit 2
      ;;
  esac
done

if ! command -v "${cmake_bin}" >/dev/null 2>&1; then
  cat >&2 <<EOF
CMake was not found ('${cmake_bin}').
Install CMake >= 3.21 (for example 'brew install cmake' or
'python3 -m pip install cmake') or set CMAKE_BIN=/path/to/cmake, then rerun.
The CLAP itself can still be built without CMake with:
  cd rust && cargo xtask bundle nf-plugin --release
EOF
  exit 1
fi

printf '\n== CLAP bundle ==\n'
cargo xtask bundle nf-plugin --release

if [[ ! -d "${clap_bundle}" ]]; then
  echo "expected CLAP bundle at '${clap_bundle}' but it does not exist" >&2
  exit 1
fi

printf '\n== VST3 + AUv2 wrappers ==\n'
# macos_include_clap_in_bundle() is a PRE_BUILD command. If the bundle already
# exists and the wrapper itself is up to date, CMake will not rerun it, leaving
# a stale embedded .clap. Always rebuild the two bundles from scratch.
rm -rf "${vst3_bundle}" "${au_bundle}"
# The AU build helper bakes the CLAP descriptor ID into its generated Cocoa
# class headers. Regenerate it on every run so a renamed/re-ID'd CLAP cannot
# leave stale headers behind.
rm -f "${wrapper_dir}/neutrafi_monitor_correction_auv2-build-helper"
rm -rf "${wrapper_dir}/neutrafi_monitor_correction_auv2-build-helper-output"

# CMAKE_POLICY_VERSION_MINIMUM keeps the VST3 SDK's older CMake files usable
# with CMake 4.x; it is ignored by 3.x.
"${cmake_bin}" \
  -S "${rust_root}/plugin-wrapper" \
  -B "${wrapper_dir}" \
  -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_POLICY_VERSION_MINIMUM=3.5 \
  -DCLAP_BUNDLE="${clap_bundle}"
"${cmake_bin}" --build "${wrapper_dir}" --config Release --parallel

# The wrappers embed the CLAP and load it through CFBundle/dlopen. Ad-hoc deep
# signing is required on current macOS before auval/hosts will load the bundle.
for bundle in "${vst3_bundle}" "${au_bundle}"; do
  if [[ -d "${bundle}" ]]; then
    codesign --force --deep --sign - "${bundle}"
  fi
done

for bundle in "${clap_bundle}" "${vst3_bundle}" "${au_bundle}"; do
  if [[ ! -e "${bundle}" ]]; then
    echo "missing build output: '${bundle}'" >&2
    exit 1
  fi
done

printf '\nBuilt:\n  %s\n  %s\n  %s\n' "${clap_bundle}" "${vst3_bundle}" "${au_bundle}"

if [[ "${install}" -eq 1 ]]; then
  printf '\n== Install ==\n'
  mkdir -p "${HOME}/Library/Audio/Plug-Ins/CLAP"
  mkdir -p "${HOME}/Library/Audio/Plug-Ins/VST3"
  mkdir -p "${HOME}/Library/Audio/Plug-Ins/Components"
  rm -rf "${HOME}/Library/Audio/Plug-Ins/CLAP/${plugin_name}.clap"
  rm -rf "${HOME}/Library/Audio/Plug-Ins/VST3/${plugin_name}.vst3"
  rm -rf "${HOME}/Library/Audio/Plug-Ins/Components/${plugin_name}.component"
  cp -R "${clap_bundle}" "${HOME}/Library/Audio/Plug-Ins/CLAP/"
  cp -R "${vst3_bundle}" "${HOME}/Library/Audio/Plug-Ins/VST3/"
  cp -R "${au_bundle}" "${HOME}/Library/Audio/Plug-Ins/Components/"
  printf 'Installed CLAP, VST3 and AUv2 in ~/Library/Audio/Plug-Ins.\n'
fi

if [[ "${run_auval}" -eq 1 ]]; then
  if ! command -v auval >/dev/null 2>&1; then
    echo "--auval requested but auval is not available" >&2
    exit 1
  fi
  printf '\n== auval ==\n'
  components="${HOME}/Library/Audio/Plug-Ins/Components"
  installed="${components}/${plugin_name}.component"
  cleanup_installed=0
  if [[ ! -d "${installed}" ]]; then
    mkdir -p "${components}"
    cp -R "${au_bundle}" "${components}/"
    cleanup_installed=1
  elif [[ "${install}" -eq 0 ]]; then
    echo "auval would test the copy already in '${components}', not this build." >&2
    echo "Add --install to replace that copy first." >&2
    exit 1
  fi
  # Refresh the AudioComponent registrar so it notices the newly copied bundle.
  killall -9 AudioComponentRegistrar 2>/dev/null || true
  sleep 1
  status=0
  auval -v aufx mcor Ntrf || status=$?
  if [[ "${cleanup_installed}" -eq 1 ]]; then
    rm -rf "${installed}"
  fi
  exit "${status}"
fi
