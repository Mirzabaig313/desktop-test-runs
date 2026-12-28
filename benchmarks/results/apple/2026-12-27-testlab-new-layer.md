# A new Metal layer can lose its last picture, 2026-12-27

An app that presents several pictures quickly on a `CAMetalLayer` it has just made, and then rests, can be left with an earlier one on the screen. Two iPhones on Firebase Test Lab, the Simulator and a native Mac app show it. On the iPhones it happens in Framebind too. The guard Framebind has since ([D-IOS-26](../../../docs/decisions.md#d-ios-26)) ended it on both iPhones on 2026-12-28.

**How it was asked.** A burst is three pictures of one colour each, and then rest. A UI test takes a picture of the screen 0.6 to 1.5 s later and compares the colour in the middle with the last one drawn; "lost" is an earlier colour. The tiny app is UIKit and Metal alone: one full-screen layer set up as the Framebind host does it (BGRA8 sRGB, two drawables, no transaction), drawn from its own thread. "Framebind" is the release gallery with a page that does the same, one colour a frame. The test programs are not in the repository.

## iPhones, without a guard

| Burst | iPhone 16 Pro, iOS 18.3 | iPhone SE (third generation), iOS 26.3 |
| --- | --- | --- |
| Tiny app, a new layer in a running app | **48 lost of 48** | **48 lost of 48** |
| Tiny app, at a launch, the layer made when the scene is active | **8 of 8** | **8 of 8** |
| Tiny app, at a launch, the layer made when the scene comes to the foreground | **3 of 8** | **4 of 8** |
| Framebind, at a launch | **4 of 7** | **4 of 7** |
| Tiny app, on a layer in use: back to back, a frame a tick, a tap, after 3 s of rest | 0 of 64 | 0 of 64 |
| Tiny app, on a return from Home with the layer kept | 0 of 32 | 0 of 32 |
| Framebind, taps on a layer in use | 0 of 28 | 0 of 28 |

- **Framebind on a return was not asked.** Its 7 returns on each phone showed the page of before, unchanged, so a lost picture could not be seen. A return's layer is a new one, which is what the first row is about.
- **It stays.** 127 of 127 lost pictures were still missing after 5 s.
- **One more frame ends it.** One more present 300 ms after the burst: 0 lost of 28 at launches and on new layers, on each phone.
- **Three drawables end it too:** 0 of 28 on each phone. They cost one more full-screen buffer all the time.
- **`presentedTime` proves nothing:** it read 0 for pictures that were on the screen.

## How soon the extra frame may come

The tiny app in the Simulator (iPhone 17, iOS 26.5), and new layers in an AppKit window on a Mac (Apple silicon, a virtual machine; the window's own picture read back):

| One more present after | Simulator, new layer | Simulator, launch | Mac, new layer |
| --- | --- | --- | --- |
| none | 81 lost of 88 | 11 of 11 | 12 of 12 |
| 1 ms | 28 of 88 | 0 of 11 | 12 of 12 |
| 20 ms | 0 of 88 | 0 of 11 | 0 of 12 |
| 50 ms | 0 of 88 | 0 of 11 | not asked |
| 100 ms | 0 of 88 | 0 of 11 | 0 of 12 |
| 300 ms | 0 of 21 | 0 of 7 | 0 of 12 |
| none, three drawables | 0 of 24 | 0 of 8 | 0 of 12 |

Drawing the second and third picture only once the first one's transaction was committed did not help (88 of 88 on a new layer, 7 of 11 at a launch); 50 ms after it, none was lost (0 of 88 and 0 of 11). Holding them back was not asked on an iPhone.

## Which moments

The tiny app without a guard:

| Burst | Simulator | Mac |
| --- | --- | --- |
| three at once on a new layer | 43 lost of 46 | 12 of 12 |
| one a display tick on a new layer, three of them | 0 of 23 | 0 of 12 |
| one a tick on a new layer for a second | 0 of 23 | not asked |
| 30 ticks on a new layer, then three at once | 0 of 23 | not asked |
| three at once after a new drawable size, on a layer in use | 0 of 46 | 0 of 12 |
| three at once on a layer in use | not asked again | 0 of 12 |

The iPhones lost pictures at Framebind's launch, whose frames come one a tick, so there a tick between two frames is not enough.

## Framebind with its guard, in the Simulator

The gallery with a page that changes its colour three times at the launch, and again right after each return from Home, whose layer is a new one: 210 launches and returns with the guard and 204 of the same build with the guard off, in turn. **None was lost with it, and none without it:** the Simulator loses the tiny app's pictures and not Framebind's, so this showed only that the guard does no harm and draws what it should. Each launch drew 5 pictures in place of 3 and nearly each return 7 in place of 5, and then the app rested.

## Framebind with its guard, on the iPhones (2026-12-28)

One run of 24 minutes on each phone, on Test Lab: the same page, guard on and off in turn, each launch followed by two returns whose page changes. "Quick" gives a new layer's first frames back to back and not one a tick. The two phones gave the same sums; they are two runs, and the launches that lost their picture were not the same ones.

| Lost of taken, the same on each phone | With the guard | Without |
| --- | --- | --- |
| Launch | **0 of 28** | **15 of 27** |
| Return, a new layer, the page changes | 0 of 56 | 0 of 54 |
| Launch, quick | 0 of 27 | 0 of 27 |
| Return, quick | 0 of 54 | 0 of 54 |

| The tiny app, the same on each phone | One more present after 100 ms | None |
| --- | --- | --- |
| Launch | 0 of 13 | 14 of 14 |
| Three at once on a new layer | 0 of 13 | 14 of 14 |
| One a tick on a new layer | 0 of 13 | 0 of 14 |
| After a new drawable size, on a layer in use | 0 of 26 | 0 of 28 |
| A second of frames on a new layer; the same, then three at once | 0 of 26 | 0 of 28 |

- **The guard cures the launch.** Framebind lost its picture nowhere else.
- **At a return the guard is a precaution:** the layer is new, and the tiny app loses every picture on one, but Framebind lost none there. Why was not looked into.
- **The zip was built before the recording protection (cd063cad0) was merged;** the rule of the guard is the same.

## Not known

- Whether the first extra frame, after 100 ms, is enough for Framebind by itself: it ran with both.
- Other iPhone models and other versions of iOS.
- Mac Catalyst was not asked by itself. It draws through the Mac's compositor.
- Android, Windows and Linux were not looked at.
