# Third-party notices for `framebind-apple`

Code in the Apple accessibility adapter (`src/accessibility/`) may be ported from the reference crate `accesskit_ios` 0.3.0 (`https://github.com/AccessKit/accesskit`, MIT OR Apache-2.0). The reference is read from a scratch download and is not part of this workspace. Each ported file starts with a comment that names its origin and these licences, and has a row in the last table.

## The MIT licence

The MIT licence is the licence taken from accesskit_ios's MIT OR Apache-2.0.

Copyright 2026 The AccessKit Authors

```text
Permission is hereby granted, free of charge, to any
person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the
Software without restriction, including without
limitation the rights to use, copy, modify, merge,
publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software
is furnished to do so, subject to the following
conditions:

The above copyright notice and this permission notice
shall be included in all copies or substantial portions
of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF
ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED
TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A
PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT
SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION
OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR
IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
DEALINGS IN THE SOFTWARE.
```

## The BSD licence of the Flutter-derived parts

Where a ported file's source says "Derived from the Flutter engine" (`adapter.rs`, `node.rs`, `text.rs` and `text_input.rs` of the reference), the ported file carries the Flutter engine's notice. The BSD-style licence text is the one AccessKit's repository keeps in `LICENSE.chromium`; its one copyright line is Chromium's.

Copyright 2013 The Flutter Authors. All rights reserved.

```text
// Copyright 2015 The Chromium Authors. All rights reserved.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions are
// met:
//
//    * Redistributions of source code must retain the above copyright
// notice, this list of conditions and the following disclaimer.
//    * Redistributions in binary form must reproduce the above
// copyright notice, this list of conditions and the following disclaimer
// in the documentation and/or other materials provided with the
// distribution.
//    * Neither the name of Google Inc. nor the names of its
// contributors may be used to endorse or promote products derived from
// this software without specific prior written permission.
//
// THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
// "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
// LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
// A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
// OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
// SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
// LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
// DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
// THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
// (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
// OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

Both texts are equal to `LICENSE-MIT` and `LICENSE.chromium` at AccessKit commit `6d0a5fef47a2b4a4395b8689eb6db9d35874f7f8` (compared with `cmp` on 2026-12-09) and to the copies in `vendor/accesskit_android/`.

An app that ships this host carries the BSD notice.

## Ported files

| File in `src/accessibility/` | Ported from (`accesskit_ios` 0.3.0) | Notices |
| --- | --- | --- |
| `mapping/mod.rs` | `node.rs`: the label, hint and value rules and the scroll direction mapping | AccessKit (MIT) and Flutter (BSD) |
| `mapping/traits.rs` | `node.rs`: the role-to-trait and role-to-container-type tables | AccessKit (MIT) and Flutter (BSD) |
| `mapping/filter.rs` | `filters.rs`: the leaf and container rule and the element at a point; `node.rs`: the action lists and `can_be_focused` it reads | AccessKit (MIT) and Flutter (BSD) |
| `mapping/frames.rs` | `node.rs`: the frame source; `util.rs`: the pixel-to-point step | AccessKit (MIT) and Flutter (BSD) |
| `mapping/events.rs` | `event.rs`: the change handler, the layout-change rule and the live-region announcements | AccessKit (MIT) |
| `mapping/tests/shapes.rs` | `filters.rs` tests: the hit-test and focusable-container tree shapes, rewritten; `node.rs` tests: the cases for traits, container types, labels, values and frames, written afresh | AccessKit (MIT) and Flutter (BSD) |
| `uikit/mod.rs` | `adapter.rs`: the view's answers (its elements and its hit test) through an element port | AccessKit (MIT) and Flutter (BSD) |
| `uikit/element.rs` | `node.rs`: the element class (`PlatformNode`): the container answered when asked and the no-op setter, the label, value, hint, traits, frame, elements, container type, activation, increment, decrement, scroll and focus methods, and the trait constants | AccessKit (MIT) and Flutter (BSD) |
| `lookup/mod.rs` | `node.rs`: an element's node resolved through a weak reference on each read (`resolve`) | AccessKit (MIT) and Flutter (BSD) |
| `uikit/container.rs` | `context.rs`: an element made on first ask and kept by node id, released after the map's borrow; `node.rs`: the view as the container at init; `adapter.rs`: the view's elements array, autoreleased | AccessKit (MIT) and Flutter (BSD) |
| `uikit/notify.rs` | `event.rs`: posting `layoutChanged` with an element, and an announcement as an attributed string with the queue and priority keys | AccessKit (MIT) |
| `uikit/symbols.rs` | `util.rs`: the `dlsym(RTLD_DEFAULT, ...)` lookups of iOS 17's toggle trait, announcement priority key and high priority | AccessKit (MIT) |
| `appkit/mod.rs`, `appkit/element.rs`, `appkit/container.rs` | the files of `uikit/` with the same names, whose structure they keep: an element that reads its node on each question, is made on first ask and is kept by node id, and the view's answers through an element port. The AppKit methods, names and notifications are written from Apple's headers; `accesskit_macos` was not read | AccessKit (MIT) and Flutter (BSD) |
