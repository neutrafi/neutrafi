# Third-party notices — Neutrafi Monitor Correction

The plugin is part of Neutrafi and is licensed **AGPL-3.0-only** (see the
repository's [LICENSE](../../../LICENSE)). It is built with this permissively
licensed stack:

| Component | Version pinned here | Licence | How it is used |
|---|---|---|---|
| [nice-plug](https://codeberg.org/RustAudio/nice-plug) | 0.4.2 (crates.io) | ISC | CLAP wrapper and parameter framework |
| [nice-plug-core / nice-plug-derive / nice-log](https://codeberg.org/RustAudio/nice-plug) | 0.4.2 / 0.1.2 / 0.3.1 (crates.io) | ISC | nice-plug support crates |
| [`nice-plug-egui`](https://codeberg.org/RustAudio/nice-plug) | 0.6.0 (crates.io) | ISC | egui editor adapter |
| [`nice-plug-xtask`](https://codeberg.org/RustAudio/nice-plug) | 0.1.1 (crates.io) | ISC | CLAP bundle helper (build tool only) |
| [egui / epaint](https://github.com/emilk/egui) | 0.37.0 | MIT OR Apache-2.0 | Editor widgets and painting |
| [`egui-baseview`](https://github.com/RustAudio/egui-baseview) | 0.9.0 (crates.io) | MIT | egui window integration |
| [baseview](https://github.com/RustAudio/baseview) | 0.4.2 (crates.io) | MIT OR Apache-2.0 | Parented editor window |
| [glow](https://github.com/grovesNL/glow) | 0.17.0 | MIT OR Apache-2.0 | OpenGL backend used by egui-baseview |
| [CLAP](https://github.com/free-audio/clap) | 1.2.10 (wrapper) / ABI via nice-plug's `clap-sys` 0.5.0 | MIT | C ABI |
| [clap-wrapper](https://github.com/free-audio/clap-wrapper) | v0.17.0 | MIT | CLAP → VST3 / AUv2 |
| [VST3 SDK](https://github.com/steinbergmedia/vst3sdk) | v3.8.0_build_66 (3.8.0) | MIT | VST3 wrapper only |
| [AudioUnitSDK](https://github.com/apple/AudioUnitSDK) | AudioUnitSDK-1.1.0 | Apache-2.0 | AUv2 wrapper only |
| [`{fmt}`](https://github.com/fmtlib/fmt) | vendored in clap-wrapper | MIT | clap-wrapper formatting |
| [PreSonus plugin extensions](https://github.com/fenderdigital/presonus-plugin-extension) | vendored in clap-wrapper | Public domain | clap-wrapper VST3 gain-reduction extension |
| [Inter](https://github.com/rsms/inter) | 4.1 (`assets/fonts/Inter-Regular.ttf`) | OFL-1.1 | Editor text |
| [JetBrains Mono](https://github.com/JetBrains/JetBrainsMono) | 2.304 (`assets/fonts/JetBrainsMono-Regular.ttf`) | OFL-1.1 | Editor wordmark, numbers and overline labels |
| [rfd](https://github.com/PolyMeilex/rfd) | 0.18.0 | MIT | Native file dialog for Load file… |
| [tracing-subscriber](https://github.com/tokio-rs/tracing) | 0.3.24 | MIT | Logging dispatch enabled by nice-plug's `tracing-subscriber` feature |

The native nice-plug VST3 exporter is **not** linked: `nice-plug` is built with
`default-features = false`, the `vst3` feature stays off, and this crate does
not implement `Vst3Plugin`. VST3 and AUv2 are produced by clap-wrapper from the
CLAP. `nf-eq`, `nf-profile` and `nf-target` are the workspace's own
AGPL-3.0-only crates.

nice-plug 0.4.2 is used from crates.io without local patches. Upstream 0.4.0
includes the malformed-state length protection and the host parameter rescan
after a state change. egui 0.37 is used from crates.io unchanged.

## ISC — nice-plug

```text
ISC License

Copyright (c) 2022-2024 Robbert van der Helm

Permission to use, copy, modify, and/or distribute this software for any
purpose with or without fee is hereby granted, provided that the above
copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH
REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY
AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT,
INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM
LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR
OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR
PERFORMANCE OF THIS SOFTWARE.
```

## MIT / Apache-2.0 — editor stack

`egui`, `epaint`, `baseview`, `glow` and the windowing/GL transitives are
licensed under MIT OR Apache-2.0; `egui-baseview` is MIT. Their exact versions
and checksums are pinned in `rust/Cargo.lock`. The MIT text below applies.

## MIT — clap-wrapper, CLAP, VST3 SDK, `{fmt}`, `clap-sys`, egui stack

Copyright holders of the MIT-licensed components:

- clap-wrapper: Copyright (c) 2022 defiantnerd
- CLAP: Copyright (c) 2021 Alexandre BIQUE
- VST3 SDK: Copyright (c) 2025 Steinberg Media Technologies GmbH
- `{fmt}`: Copyright (c) 2012-present, Victor Zverovich and {fmt} contributors
- `clap-sys`: Copyright (c) 2021 Micah Johnston and contributors
- rfd: Copyright (c) 2022 Bartłomiej Maryńczak
- egui/epaint: Copyright (c) 2018-2024 Emil Ernerfeldt and contributors
- tracing-subscriber: Copyright (c) 2019 Tokio Contributors
- egui-baseview: Copyright (c) 2022 Billy Messenger
- baseview: Copyright (c) 2015-2022 RustAudio contributors
- glow: Copyright (c) 2018 Joshua Groves and contributors

```text
MIT License

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## OFL-1.1 - Inter, JetBrains Mono

Inter is Copyright (c) 2016 The Inter Project Authors
(https://github.com/rsms/inter). JetBrains Mono is Copyright 2020 The JetBrains
Mono Project Authors (https://github.com/JetBrains/JetBrainsMono). Both fonts
are licensed under the SIL Open Font License, Version 1.1. The full licence
texts sit beside the bundled font files at
`assets/fonts/Inter-OFL.txt` and `assets/fonts/JetBrainsMono-OFL.txt`.

## Apache-2.0 — AudioUnitSDK

AudioUnitSDK is Copyright (c) Apple Inc. and is licensed under the Apache
License, Version 2.0. AudioUnitSDK is compiled unmodified by clap-wrapper.

```text
Licensed under the Apache License, Version 2.0 (the "License");
you may not use this file except in compliance with the License.
You may obtain a copy of the License at

    http://www.apache.org/licenses/LICENSE-2.0

Unless required by applicable law or agreed to in writing, software
distributed under the License is distributed on an "AS IS" BASIS,
WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
See the License for the specific language governing permissions and
limitations under the License.
```

Release artifacts that include the AUv2 wrapper must ship the full Apache-2.0
text (the pinned SDK contains it at `AudioUnitSDK/LICENSE.txt`) and preserve
Apple's copyright and attribution notices. No NOTICE file is present in the
pinned AudioUnitSDK 1.1.0 tree.

## Trademarks

**VST is a trademark of Steinberg Media Technologies GmbH.** It is used here
only as a descriptive format name. There is no "VST" in the product name,
company name, bundle name or logo, and no VST logo is used. "CLAP" and
"Audio Unit" are used descriptively as format names.
