//! The Windows resource file (`.res`) an app's exe is linked with: its icon, its version
//! information and its manifest, written here so that a build needs no `rc.exe` and no crate.
//!
//! The layouts are those of Microsoft's pages "Resource File Formats", `RESOURCEHEADER`,
//! `NEWHEADER`, `RESDIR`, `VS_VERSIONINFO`, `StringFileInfo`, `StringTable`, `String`,
//! `VarFileInfo`, `Var` and `VS_FIXEDFILEINFO`. The empty entry a 32-bit resource file starts with is on none of them;
//! LLVM's reader of these files requires it, and `rc.exe` writes it.
//!
//! The title, the names and the icon come from the app's files, so they are untrusted here: each
//! is checked against a fixed rule and refused ([`ResourceError`]), never cut or repaired. What
//! passes holds no character that XML or a version string gives a meaning. The writer is pure.

use std::fmt;

use crate::project::apple::is_label;

/// The most bytes of an icon file; the port's `read` holds the same bound.
pub(crate) const MAX_ICON_BYTES: usize = 1024 * 1024;

/// The most images in one icon file. Windows' own icons hold about ten.
pub(crate) const MAX_ICON_IMAGES: usize = 64;

/// The most bytes of the exe's name, without `.exe`.
pub(crate) const MAX_EXE_NAME_BYTES: usize = 64;

/// The most bytes of the version's text.
pub(crate) const MAX_VERSION_BYTES: usize = 64;

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;
const RT_MANIFEST: u16 = 24;

/// The id of the icon group, the version and the manifest. For a manifest, 1 is the id of an
/// exe that hosts no plug-ins: it holds for the whole process ("Using Side-by-Side Assemblies
/// as a Resource" gives 2 and 3 other uses).
const RESOURCE_ID: u16 = 1;

/// `MOVEABLE | PURE`, as `rc.exe` writes a version and a manifest. Windows ignores the flags.
const MEMORY_FLAGS: u16 = 0x0030;

/// US English, the language of the version's strings and of every entry.
const LANGUAGE: u16 = 0x0409;
/// UTF-16, the code page the version's strings are in.
const CODE_PAGE: u16 = 0x04B0;
/// [`LANGUAGE`] and [`CODE_PAGE`] as the string table's key.
const STRING_TABLE_KEY: &str = "040904B0";

/// Every header, and every block of a version, starts at a multiple of this.
const ALIGNMENT_BYTES: usize = 4;
/// A resource header whose type and name are numbers, as all of them are here.
const HEADER_BYTES: u32 = 32;

const ICON_HEADER_BYTES: usize = 6;
const ICON_ENTRY_BYTES: usize = 16;
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
/// The largest side an icon's entry can give a bitmap.
const MAX_BITMAP_SIDE_PX: u32 = 256;
/// The size a `BITMAPINFOHEADER` gives itself.
const BITMAP_HEADER_BYTES: u32 = 40;

const FIXED_SIGNATURE: u32 = 0xFEEF_04BD;
const FIXED_LAYOUT_VERSION: u32 = 0x0001_0000;
const FLAGS_MASK: u32 = 0x3F;
/// `VS_FF_PRERELEASE`.
const PRERELEASE: u32 = 0x02;
/// `VOS_NT_WINDOWS32`.
const WINDOWS_NT: u32 = 0x0004_0004;
/// `VFT_APP`.
const APPLICATION: u32 = 1;

/// What an app's exe carries.
#[derive(Clone, Copy)]
pub(crate) struct Resources<'a> {
    /// The bytes of the app's `icon.ico`.
    pub(crate) icon: &'a [u8],
    /// `desktop.title`: the program's name in Explorer and in the Task Manager.
    pub(crate) title: &'a str,
    /// The exe's name without `.exe`.
    pub(crate) exe_name: &'a str,
    /// The app's Cargo version, such as `1.2.3` or `1.2.3-beta.1`.
    pub(crate) version: &'a str,
}

/// Lengths only: the values are the app's settings.
impl fmt::Debug for Resources<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Resources")
            .field("icon_bytes", &self.icon.len())
            .field("title_bytes", &self.title.len())
            .field("exe_name_bytes", &self.exe_name.len())
            .field("version_bytes", &self.version.len())
            .finish()
    }
}

/// Why no resource file was written. Each sentence names the value's place, never the value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResourceError {
    /// The title breaks the rule of `create --name`.
    Title,
    /// The exe's name is not letters, digits, `_` and `-`, or is too long.
    ExeName,
    /// The version is not `major.minor.patch` with an optional suffix, or is too long.
    Version,
    /// A number of the version does not fit the 16 bits Windows gives it.
    VersionNumber,
    /// The icon file is refused for this reason.
    Icon(&'static str),
}

impl fmt::Display for ResourceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Title => formatter.write_str(
                "the app's title is not 1 to 50 printable ASCII characters without <, >, &, a \
                 quote or a backslash, and with no @, ? or space first and no space last",
            ),
            Self::ExeName => write!(
                formatter,
                "the exe's name is not 1 to {MAX_EXE_NAME_BYTES} ASCII letters, digits, _ and -"
            ),
            Self::Version => write!(
                formatter,
                "the app's version is not major.minor.patch with an optional suffix, in at most \
                 {MAX_VERSION_BYTES} characters"
            ),
            Self::VersionNumber => write!(
                formatter,
                "a number of the app's version is over {}, the most Windows takes",
                u16::MAX
            ),
            Self::Icon(reason) => write!(formatter, "icon.ico {reason}"),
        }
    }
}

impl std::error::Error for ResourceError {}

/// The resource file of `resources`: the empty first entry, the icon's images, their group, the
/// version and the manifest, each entry at a multiple of four bytes.
pub(crate) fn write(resources: &Resources<'_>) -> Result<Vec<u8>, ResourceError> {
    if !is_label(resources.title) {
        return Err(ResourceError::Title);
    }
    if !is_exe_name(resources.exe_name) {
        return Err(ResourceError::ExeName);
    }
    let version = Version::parse(resources.version)?;
    let images = icon_images(resources.icon)?;

    let mut file = Vec::new();
    push_entry(&mut file, 0, 0, &[]);
    for (id, image) in (1..).zip(&images) {
        push_entry(&mut file, RT_ICON, id, image.bytes);
    }
    push_entry(&mut file, RT_GROUP_ICON, RESOURCE_ID, &icon_group(&images));
    let version_block = version_block(resources, &version);
    push_entry(&mut file, RT_VERSION, RESOURCE_ID, &version_block);
    let manifest = manifest(resources.exe_name, &version);
    push_entry(&mut file, RT_MANIFEST, RESOURCE_ID, manifest.as_bytes());
    Ok(file)
}

/// The exe's name goes into a file name, a version string and an XML attribute, and none of
/// these characters means anything there.
fn is_exe_name(name: &str) -> bool {
    (1..=MAX_EXE_NAME_BYTES).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

/// Appends one resource: its header, its data, and zeros up to the next entry's place. Type and
/// name 0 with no data is the empty entry that starts the file, whose other fields are 0 too.
fn push_entry(file: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    let is_first = kind == 0;
    push_u32(file, length_u32(data));
    push_u32(file, HEADER_BYTES);
    for number in [kind, id] {
        // 0xFFFF says that a number follows, not a name.
        push_u16(file, 0xFFFF);
        push_u16(file, number);
    }
    push_u32(file, 0);
    push_u16(file, if is_first { 0 } else { MEMORY_FLAGS });
    push_u16(file, if is_first { 0 } else { LANGUAGE });
    push_u32(file, 0);
    push_u32(file, 0);
    file.extend_from_slice(data);
    align(file);
}

/// One image of the icon file.
struct IconImage<'a> {
    /// The entry's width, height (0 for 256), colour count, zero byte, planes, bit count and
    /// byte length: the same 12 bytes in the icon file and in the group.
    description: [u8; 12],
    bytes: &'a [u8],
}

/// The images of icon file `icon`, in its order. Every offset and length is checked against the
/// file, and each image must be a PNG or a bitmap of the size its entry gives.
fn icon_images(icon: &[u8]) -> Result<Vec<IconImage<'_>>, ResourceError> {
    if icon.len() > MAX_ICON_BYTES {
        return Err(ResourceError::Icon("is larger than 1 MiB"));
    }
    let header = array_at::<ICON_HEADER_BYTES>(icon, 0)
        .filter(|header| header[..4] == [0, 0, 1, 0])
        .ok_or(ResourceError::Icon("is not an icon file"))?;
    let count = usize::from(u16::from_le_bytes([header[4], header[5]]));
    if count == 0 {
        return Err(ResourceError::Icon("holds no image"));
    }
    if count > MAX_ICON_IMAGES {
        return Err(ResourceError::Icon("holds more than 64 images"));
    }
    let table_end = ICON_HEADER_BYTES + count * ICON_ENTRY_BYTES;
    if icon.len() < table_end {
        return Err(ResourceError::Icon("ends inside its table of images"));
    }
    (0..count)
        .map(|index| {
            let at = ICON_HEADER_BYTES + index * ICON_ENTRY_BYTES;
            let entry = array_at::<ICON_ENTRY_BYTES>(icon, at)
                .ok_or(ResourceError::Icon("ends inside its table of images"))?;
            icon_image(icon, &entry, table_end)
        })
        .collect()
}

/// The image that `entry` of icon file `icon` names, past the table that ends at `table_end`.
fn icon_image<'a>(
    icon: &'a [u8],
    entry: &[u8; ICON_ENTRY_BYTES],
    table_end: usize,
) -> Result<IconImage<'a>, ResourceError> {
    let [description @ .., o0, o1, o2, o3] = *entry;
    let start = usize::try_from(u32::from_le_bytes([o0, o1, o2, o3])).ok();
    let length = u32_le(&description, 8).and_then(|length| usize::try_from(length).ok());
    let bytes = start
        .zip(length)
        .filter(|(start, _)| *start >= table_end)
        .and_then(|(start, length)| icon.get(start..start.checked_add(length)?))
        .ok_or(ResourceError::Icon("names an image outside the file"))?;
    let (width, height) = image_size(bytes).ok_or(ResourceError::Icon(
        "holds an image that is no PNG or bitmap",
    ))?;
    if !is_side(description[0], width) || !is_side(description[1], height) {
        return Err(ResourceError::Icon(
            "holds an image of another size than its table says",
        ));
    }
    let mut description = description;
    description[3] = 0;
    Ok(IconImage { description, bytes })
}

/// Whether an entry's `side` is `pixels`; 0 stands for 256 and more, which one byte cannot hold.
fn is_side(side: u8, pixels: u32) -> bool {
    match side {
        0 => pixels >= 256,
        side => u32::from(side) == pixels,
    }
}

/// The width and height an icon's image gives itself: a PNG's in its first chunk, a bitmap's in
/// its header, whose height counts the colours and the mask. None for any other bytes, for a PNG
/// side over the 31 bits its format gives it, and for a bitmap side over 256, which a negative
/// number reads as.
fn image_size(image: &[u8]) -> Option<(u32, u32)> {
    if image.starts_with(&PNG_SIGNATURE) {
        let header = array_at::<4>(image, 12)?;
        let width = u32::from_be_bytes(array_at(image, 16)?);
        let height = u32::from_be_bytes(array_at(image, 20)?);
        let fits = width.max(height) <= i32::MAX.unsigned_abs();
        return (header == *b"IHDR" && fits).then_some((width, height));
    }
    if u32_le(image, 0)? != BITMAP_HEADER_BYTES {
        return None;
    }
    array_at::<{ BITMAP_HEADER_BYTES as usize }>(image, 0)?;
    let width = u32_le(image, 4)?;
    let doubled = u32_le(image, 8)?;
    let height = doubled / 2;
    let fits = width.max(height) <= MAX_BITMAP_SIDE_PX;
    (doubled % 2 == 0 && fits).then_some((width, height))
}

/// The group that names `images`, whose resource ids count from 1.
fn icon_group(images: &[IconImage<'_>]) -> Vec<u8> {
    let mut group = Vec::new();
    push_u16(&mut group, 0);
    push_u16(&mut group, 1);
    push_u16(&mut group, length_u16(images.len()));
    for (id, image) in (1..).zip(images) {
        group.extend_from_slice(&image.description);
        push_u16(&mut group, id);
    }
    group
}

/// An app's version as Windows holds it.
struct Version {
    major: u16,
    minor: u16,
    patch: u16,
    is_prerelease: bool,
}

impl Version {
    /// Reads `major.minor.patch`, then an optional `-` or `+` suffix of ASCII letters, digits,
    /// `.`, `-` and `+`.
    fn parse(text: &str) -> Result<Self, ResourceError> {
        if text.len() > MAX_VERSION_BYTES {
            return Err(ResourceError::Version);
        }
        let core_end = text.find(['-', '+']).unwrap_or(text.len());
        let (core, suffix) = text.split_at(core_end);
        let is_suffix_valid = suffix.is_empty()
            || (suffix.len() > 1
                && suffix.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'+')
                }));
        let parts: Vec<&str> = core.split('.').collect();
        let [major, minor, patch] = parts[..] else {
            return Err(ResourceError::Version);
        };
        if !is_suffix_valid {
            return Err(ResourceError::Version);
        }
        Ok(Self {
            major: version_number(major)?,
            minor: version_number(minor)?,
            patch: version_number(patch)?,
            is_prerelease: suffix.starts_with('-'),
        })
    }
}

fn version_number(text: &str) -> Result<u16, ResourceError> {
    // `parse` alone would take `+1`.
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(ResourceError::Version);
    }
    text.parse().map_err(|_| ResourceError::VersionNumber)
}

/// The version resource: the numbers, the strings Explorer shows, and the one language they are
/// in. It names no company, as the app's settings hold none.
fn version_block(resources: &Resources<'_>, version: &Version) -> Vec<u8> {
    let file_name = format!("{}.exe", resources.exe_name);
    let strings = [
        ("FileDescription", resources.title),
        ("FileVersion", resources.version),
        ("InternalName", resources.exe_name),
        ("OriginalFilename", file_name.as_str()),
        ("ProductName", resources.title),
        ("ProductVersion", resources.version),
    ]
    .map(|(key, value)| Block::text(key, value).bytes());
    let table = Block::parent(STRING_TABLE_KEY, &strings).bytes();
    let string_info = Block::parent("StringFileInfo", &[table]).bytes();

    let mut language = Vec::new();
    push_u16(&mut language, LANGUAGE);
    push_u16(&mut language, CODE_PAGE);
    let translation = Block::binary("Translation", language, &[]).bytes();
    let language_info = Block::parent("VarFileInfo", &[translation]).bytes();

    Block::binary(
        "VS_VERSION_INFO",
        fixed_info(version),
        &[string_info, language_info],
    )
    .bytes()
}

/// `VS_FIXEDFILEINFO`: the file's and the product's version are the app's.
fn fixed_info(version: &Version) -> Vec<u8> {
    let high = (u32::from(version.major) << 16) | u32::from(version.minor);
    let low = u32::from(version.patch) << 16;
    let flags = if version.is_prerelease { PRERELEASE } else { 0 };
    let mut fixed = Vec::new();
    for field in [
        FIXED_SIGNATURE,
        FIXED_LAYOUT_VERSION,
        high,
        low,
        high,
        low,
        FLAGS_MASK,
        flags,
        WINDOWS_NT,
        APPLICATION,
        // No subtype, and no date: the same input gives the same bytes.
        0,
        0,
        0,
    ] {
        push_u32(&mut fixed, field);
    }
    fixed
}

/// One block of a version resource: its key, its value and the blocks inside it.
struct Block<'a> {
    key: &'a str,
    is_text: bool,
    /// The value's length in the unit its kind has: UTF-16 units for text, bytes for the rest.
    value_length: usize,
    value: Vec<u8>,
    children: &'a [Vec<u8>],
}

impl<'a> Block<'a> {
    fn text(key: &'a str, value: &str) -> Self {
        let value = zero_ended_utf16(value);
        Self {
            key,
            is_text: true,
            value_length: value.len() / 2,
            value,
            children: &[],
        }
    }

    fn binary(key: &'a str, value: Vec<u8>, children: &'a [Vec<u8>]) -> Self {
        Self {
            key,
            is_text: false,
            value_length: value.len(),
            value,
            children,
        }
    }

    /// A block that holds only other blocks.
    fn parent(key: &'a str, children: &'a [Vec<u8>]) -> Self {
        Self {
            key,
            is_text: true,
            value_length: 0,
            value: Vec::new(),
            children,
        }
    }

    /// The block's bytes. Its value and each child start at a multiple of four bytes; its own
    /// length counts those zeros and not the ones after its end, which its parent adds.
    fn bytes(&self) -> Vec<u8> {
        let mut block = Vec::new();
        push_u16(&mut block, 0);
        push_u16(&mut block, length_u16(self.value_length));
        push_u16(&mut block, u16::from(self.is_text));
        block.extend_from_slice(&zero_ended_utf16(self.key));
        if !self.value.is_empty() {
            align(&mut block);
            block.extend_from_slice(&self.value);
        }
        for child in self.children {
            align(&mut block);
            block.extend_from_slice(child);
        }
        let length = length_u16(block.len());
        block[..2].copy_from_slice(&length.to_le_bytes());
        block
    }
}

/// The exe's manifest: it runs with the rights of the program that started it, is made for
/// Windows 10 and 11, draws at each monitor's own scale and takes paths over 260 characters.
fn manifest(exe_name: &str, version: &Version) -> String {
    let Version {
        major,
        minor,
        patch,
        ..
    } = version;
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="{exe_name}" version="{major}.{minor}.{patch}.0"/>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">
      <dpiAwareness>PerMonitorV2</dpiAwareness>
      <longPathAware>true</longPathAware>
    </windowsSettings>
  </application>
</assembly>
"#
    )
}

fn zero_ended_utf16(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}

fn push_u16(bytes: &mut Vec<u8>, value: u16) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn push_u32(bytes: &mut Vec<u8>, value: u32) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn align(bytes: &mut Vec<u8>) {
    bytes.resize(bytes.len().next_multiple_of(ALIGNMENT_BYTES), 0);
}

fn length_u32(data: &[u8]) -> u32 {
    u32::try_from(data.len()).expect("the icon's bound holds every resource under 4 GiB")
}

fn length_u16(length: usize) -> u16 {
    u16::try_from(length).expect("the bounds of the title, the names and the version hold it")
}

fn array_at<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
    bytes.get(at..at.checked_add(N)?)?.try_into().ok()
}

fn u32_le(bytes: &[u8], at: usize) -> Option<u32> {
    array_at(bytes, at).map(u32::from_le_bytes)
}
