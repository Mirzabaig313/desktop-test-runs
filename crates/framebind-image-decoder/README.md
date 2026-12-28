# framebind-image-decoder

The picture decoder of Framebind's Linux and Windows hosts. Android and Apple systems decode with
their own. An app does not use this crate directly.

Its one public type, `RustDecoder`, implements `ImageDecoder` of `framebind-core`. It reads PNG,
JPEG, WebP and the first frame of a GIF. Pictures are scaled down to the size asked for, turned
upright and converted to sRGB, with premultiplied alpha.

Files are not trusted:

- **Memory.** One decode uses at most 256 MiB, worked out from the file before the buffers are made.
  Decodes that need more than 64 MiB run one at a time, so two threads use at most 320 MiB, plus the
  files themselves.
- **Time.** A decode takes at most 10 s and can be cancelled. Only the decode of a lossy WebP cannot
  be stopped, so one that could take more than about 1 s is refused: any past 37 megapixels, 24
  megapixels past 3.9 MB, and 12 past 7.4 MB. This was measured on one Linux machine, and a slower
  computer takes longer.
- **Panics.** A panic in a decoding package is caught, and the file is refused as malformed.
- **Metadata.** The packages see only the parts of a file that make the picture. This crate reads
  the containers of PNG, WebP and GIF, the EXIF orientation and the colour profile itself.

Colour profiles are ICC profiles, versions 2 and 4, of up to 64 KiB, made of three primaries and
three curves or of one grey curve. Any other profile is ignored, and the picture is taken as sRGB.

`image-webp` 0.2.5 decodes a few unusual lossless WebP files differently from libwebp (its pull
requests 209 and 228). Its version is pinned, because the limits above depend on its code.

The crate has no `unsafe` code, and neither do `png`, `zune-jpeg`, `image-webp` and `gif` as it uses
them. `crc32fast` and `simd-adler32` below them have some. The pixel buffers of this crate are wiped
when they drop. Those of the packages are wiped only by the app's allocator, which does so unless
the app turns that off.

The crate is for Framebind's own hosts and may change in any release.

## Licence

MIT OR Apache-2.0, at your option.
