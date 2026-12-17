# Third-party notices — Neutrafi Monitor Correction

The plugin is part of Neutrafi and is licensed **AGPL-3.0-only** (see the
repository's [LICENSE](../../../LICENSE)). It is built with this permissively
licensed stack:

| Component | Version pinned here | Licence | How it is used |
|---|---|---|---|
| [nih-plug](https://github.com/robbert-vdh/nih-plug) | git `de421011f41a6d10fc8c7a6084e4f4dee0143683`, **vendored and patched** under `rust/third_party/nih-plug/` | ISC | CLAP wrapper and parameter framework |
| [`nih_plug_egui`](https://github.com/robbert-vdh/nih-plug/tree/master/nih_plug_egui) | same pinned revision | ISC | egui editor adapter |
| [egui / epaint](https://github.com/emilk/egui) | 0.31.1 | MIT OR Apache-2.0 | Editor widgets and painting |
| [`egui-baseview`](https://github.com/BillyDM/egui-baseview) | git `ec70c3fe6b2f070dcacbc22924431edbe24bd1c0` | MIT | egui window integration |
| [baseview](https://github.com/RustAudio/baseview) | git `9a0b42c09d712777b2edb4c5e0cb6baf21e988f0` | MIT OR Apache-2.0 | Parented editor window |
| [glow](https://github.com/grovesNL/glow) | 0.16.0 | MIT OR Apache-2.0 | OpenGL backend used by egui-baseview |
| [CLAP](https://github.com/free-audio/clap) | 1.2.10 (wrapper) / 1.2.2 ABI via nih-plug's `clap-sys` | MIT | C ABI |
| [clap-wrapper](https://github.com/free-audio/clap-wrapper) | v0.17.0 | MIT | CLAP → VST3 / AUv2 |
| [VST3 SDK](https://github.com/steinbergmedia/vst3sdk) | v3.8.0_build_66 (3.8.0) | MIT | VST3 wrapper only |
| [AudioUnitSDK](https://github.com/apple/AudioUnitSDK) | AudioUnitSDK-1.1.0 | Apache-2.0 | AUv2 wrapper only |
| [`{fmt}`](https://github.com/fmtlib/fmt) | vendored in clap-wrapper | MIT | clap-wrapper formatting |
| [PreSonus plugin extensions](https://github.com/fenderdigital/presonus-plugin-extension) | vendored in clap-wrapper | Public domain | clap-wrapper VST3 gain-reduction extension |
| [Inter](https://github.com/rsms/inter) | 4.1 (`assets/fonts/Inter-Regular.ttf`) | OFL-1.1 | Editor text |
| [JetBrains Mono](https://github.com/JetBrains/JetBrainsMono) | 2.304 (`assets/fonts/JetBrainsMono-Regular.ttf`) | OFL-1.1 | Editor wordmark, numbers and overline labels |
| [rfd](https://github.com/PolyMeilex/rfd) | 0.17.2 | MIT | Native file dialog for Load file… |

`vst3-sys` (GPL-3.0) is **not** linked: `nih_plug` is built with
`default-features = false` and this crate does not implement `Vst3Plugin`.
`nf-eq`, `nf-profile` and `nf-target` are the workspace's own
AGPL-3.0-only crates.

## Modifications to nih-plug

Neutrafi vendors only the `nih_plug` crate and its `nih_plug_derive` path
dependency from the pinned revision. Two local changes in
`src/wrapper/clap/wrapper.rs` fix CLAP state loading: the state length prefix is
capped and read in bounded chunks before allocation, and a successful state
load requests a host parameter rescan. The exact diff, provenance and update
procedure are in
[`rust/third_party/nih-plug/PATCHES.md`](../../third_party/nih-plug/PATCHES.md).
All other vendored files are unchanged; the upstream ISC licence text is
reproduced below and in `rust/third_party/nih-plug/LICENSE`.

## ISC — nih-plug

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
