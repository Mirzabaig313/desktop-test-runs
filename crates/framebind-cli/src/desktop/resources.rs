//! Writes the Windows resource file (`.res`) with an app's icon, version information and manifest,
//! so a build needs no `rc.exe`.
//!
//! The layouts are in Microsoft's "Resource File Formats", `RESOURCEHEADER`, `NEWHEADER`, `RESDIR`,
//! `VS_VERSIONINFO` and `VS_FIXEDFILEINFO`. The empty entry at the start of the file is not
//! documented there, but `rc.exe` writes it and LLVM requires it.
//!
//! Title, names and icon are untrusted. Each is checked, and none holds a character that XML or a
//! version string gives a meaning.

use std::fmt;

use crate::project::apple::is_label;

/// Also the limit of one read through the port.
pub(crate) const MAX_ICON_BYTES: usize = 1024 * 1024;

/// Windows' own icons hold about ten.
pub(crate) const MAX_ICON_IMAGES: usize = 64;

/// Without `.exe`.
pub(crate) const MAX_EXE_NAME_BYTES: usize = 64;

pub(crate) const MAX_VERSION_BYTES: usize = 64;

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;
const RT_MANIFEST: u16 = 24;

/// For a manifest, 1 means that it holds for the whole process. The icon group and the version have
/// the same id.
const RESOURCE_ID: u16 = 1;

/// `MOVEABLE
///
/// PURE`, as `rc.exe` writes them. Windows ignores these flags.
const MEMORY_FLAGS: u16 = 0x0030;

/// US English.
const LANGUAGE: u16 = 0x0409;
/// UTF-16.
const CODE_PAGE: u16 = 0x04B0;
/// [`LANGUAGE`] and [`CODE_PAGE`] in hexadecimal.
const STRING_TABLE_KEY: &str = "040904B0";

/// Every header and every block of a version starts at a multiple of it.
const ALIGNMENT_BYTES: usize = 4;
/// The size of a header whose type and name are both numbers.
const HEADER_BYTES: u32 = 32;

const ICON_HEADER_BYTES: usize = 6;
const ICON_ENTRY_BYTES: usize = 16;
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
/// The largest side of a bitmap in an icon.
const MAX_BITMAP_SIDE_PX: u32 = 256;
/// The size field of a `BITMAPINFOHEADER`.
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

#[derive(Clone, Copy)]
pub(crate) struct Resources<'a> {
    /// The app's `icon.ico`.
    pub(crate) icon: &'a [u8],
    /// The program's name in Explorer and in the Task Manager.
    pub(crate) title: &'a str,
    /// Without `.exe`.
    pub(crate) exe_name: &'a str,
    /// The app's Cargo version.
    pub(crate) version: &'a str,
}

/// Prints lengths, not the values.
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

/// Why no resource file was written. Never holds the value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResourceError {
    Title,
    /// Not only letters, digits, `_` and `-`, or too long.
    ExeName,
    /// Not `major.minor.patch` with an optional suffix, or too long.
    Version,
    /// A number does not fit in 16 bits.
    VersionNumber,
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

/// Writes the empty first entry, the icon's images, their group, the version and the manifest.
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

/// The name goes into a file name, a version string and an XML attribute.
fn is_exe_name(name: &str) -> bool {
    (1..=MAX_EXE_NAME_BYTES).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

/// Appends an entry and pads it. Kind 0 is the empty first entry.
fn push_entry(file: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    let is_first = kind == 0;
    push_u32(file, length_u32(data));
    push_u32(file, HEADER_BYTES);
    for number in [kind, id] {
        // 0xFFFF marks a number instead of a name.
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

struct IconImage<'a> {
    /// The first 12 bytes of the image's entry, which the group repeats.
    description: [u8; 12],
    bytes: &'a [u8],
}

/// Checks every offset and length against the file, and each image against its entry.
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

/// The image that `entry` names. The table of entries ends at `table_end`.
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

/// An entry has one byte for a side, and 0 stands for 256 or more.
fn is_side(side: u8, pixels: u32) -> bool {
    match side {
        0 => pixels >= 256,
        side => u32::from(side) == pixels,
    }
}

/// The size in the image's own header. The height of a bitmap counts the mask too, so it is halved.
/// A negative side reads as a very large one and is refused.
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

/// The images have the ids from 1 on.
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

struct Version {
    major: u16,
    minor: u16,
    patch: u16,
    is_prerelease: bool,
}

impl Version {
    /// The suffix starts with `-` or `+`.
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
    // `parse` would accept `+1`.
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(ResourceError::Version);
    }
    text.parse().map_err(|_| ResourceError::VersionNumber)
}

/// Holds no company name, as the app's settings have none.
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

/// `VS_FIXEDFILEINFO`, with the app's version for the file and the product.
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

/// A block of a version resource, with the blocks inside it.
struct Block<'a> {
    key: &'a str,
    is_text: bool,
    /// In UTF-16 units for text, in bytes for anything else.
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

    /// The length counts the padding inside the block, but not the padding after it.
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

/// Runs with the rights of the caller, declares Windows 10 and 11, scales for each monitor and
/// allows long paths.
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
