# framebind-image-decoder

The picture decoder of Framebind's Linux and Windows hosts, which have no decoder of the system's
that is always there. An app does not name this crate. Android and Apple systems decode with their
own.

It has one public type, `RustDecoder`, an `ImageDecoder` of `framebind-core`. It reads PNG, JPEG,
WebP and the first frame of a GIF; every other format, HEIF, AVIF and BMP among them, is
unsupported. The picture comes out at most at the size asked for, upright, in sRGB and
premultiplied.

What it holds a file to:

- **Memory.** At most 256 MiB for one decode, the packages' own buffers included. The need is worked
  out from the file before the buffers are made, and a file past the limit is refused. For a
  lossless WebP that means reading its code tables first, since the package makes as many as the
  file names.
- **Memory of two decodes.** Of the decodes that need more than 64 MiB one runs at a time, and the
  next one waits, so two threads hold at most 320 MiB, the files themselves left out.
- **Time.** At most 10 s, the wait included, and a cancel ends a decode sooner. Both are asked at
  each point where a package gives control back. A lossy WebP is the exception: once its data is
  read, its decode runs to its end. So one that could take more than about 1 s is refused: every one
  past 37 megapixels, one of 24 megapixels past 3.9 MB and one of 12 past 7.4 MB. The times were
  measured on a Linux machine, and a slower computer takes longer.
- **A panic** in a package is caught, and the file is refused as malformed.

What the crate reads itself:

- **The containers** of PNG, WebP and GIF. The packages see only the parts that make the one
  picture.
- **Colour profiles.** ICC profiles made of three primaries and three curves, or of one grey curve,
  versions 2 and 4, of at most 64 KiB, converted to sRGB, clipped. A profile of another kind, a cut
  one and a malformed one are ignored, and the picture's colours are read as sRGB.
- **Orientation.** The one EXIF tag that says how a photo is turned, from a block of at most 64 KiB.

A few lossless WebP files that no usual program writes show other pixels here than in libwebp:
`image-webp` 0.2.5 reads the predictor modes 14 and 15 and the order of two symbols in a code in its
own way (its pull requests 209 and 228). Its version is exact, since the memory and the time above
are worked out from its code.

Its tests pass on Linux (x86_64), and on Windows Server 2022, Windows Server 2025 and a Windows 11 on
Arm (2026-12-28). The times above were not measured on Windows.

The crate forbids `unsafe`, and so do its packages as it uses them: `png`, `zune-jpeg` (without its
processor instructions, which need `unsafe`), `image-webp` and `gif`. Below them `crc32fast` and
`simd-adler32` have some, for checksums. The buffers this crate makes for pixels are wiped when they
drop. Those of the packages are wiped only by an allocator that wipes what it frees, which every
Framebind app has unless it turns that off.

It is for Framebind's own hosts, outside the version promise that `framebind-core`'s documentation
states.

## Licence

MIT OR Apache-2.0, at your option.
