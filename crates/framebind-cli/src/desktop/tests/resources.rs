//! The resource file read back by a strict reader of its own, written from Microsoft's pages: a
//! byte that is not where the format puts it fails the read.

use crate::desktop::resources::{
    MAX_EXE_NAME_BYTES, MAX_ICON_BYTES, MAX_ICON_IMAGES, MAX_VERSION_BYTES, ResourceError,
    Resources, write,
};

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;
const RT_MANIFEST: u16 = 24;

/// The empty entry each 32-bit resource file starts with.
const EMPTY_ENTRY: [u8; 32] = [
    0, 0, 0, 0, 0x20, 0, 0, 0, 0xFF, 0xFF, 0, 0, 0xFF, 0xFF, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0,
];

/// The start of a PNG of `side` by `side` pixels, padded to `length` bytes: what the writer reads.
pub(super) fn png(side: u32, length: usize) -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    png.extend(side.to_be_bytes());
    png.extend(side.to_be_bytes());
    png.resize(length, 0xAB);
    png
}

/// A bitmap image of `side` by `side` pixels, its height doubled for the mask.
fn bitmap(side: u32) -> Vec<u8> {
    let mut bitmap = 40_u32.to_le_bytes().to_vec();
    bitmap.extend(side.to_le_bytes());
    bitmap.extend((side * 2).to_le_bytes());
    bitmap.resize(48, 0);
    bitmap
}

/// An icon file of `images`, each with the side its entry gives (0 for 256).
pub(super) fn ico(images: &[(u8, Vec<u8>)]) -> Vec<u8> {
    let mut icon = vec![0, 0, 1, 0];
    icon.extend((images.len() as u16).to_le_bytes());
    let mut offset = 6 + images.len() * 16;
    for (side, bytes) in images {
        icon.extend([*side, *side, 0, 0, 1, 0, 32, 0]);
        icon.extend((bytes.len() as u32).to_le_bytes());
        icon.extend((offset as u32).to_le_bytes());
        offset += bytes.len();
    }
    for (_, bytes) in images {
        icon.extend(bytes);
    }
    icon
}

/// Three images, two of them with a length that is no multiple of four.
fn usual_icon() -> Vec<u8> {
    ico(&[(16, bitmap(16)), (48, png(48, 61)), (0, png(256, 90))])
}

fn usual(icon: &[u8]) -> Resources<'_> {
    Resources {
        icon,
        title: "My Notes",
        exe_name: "my-notes",
        version: "1.2.3",
    }
}

fn written() -> Vec<u8> {
    write(&usual(&usual_icon())).expect("written")
}

fn u16_of(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(bytes[at..at + 2].try_into().expect("two bytes"))
}

fn u32_of(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"))
}

struct Entry {
    at: usize,
    kind: u16,
    id: u16,
    language: u16,
    data: Vec<u8>,
}

/// Every entry of a resource file, each header at a multiple of four, every gap zeros, and
/// nothing after the last.
fn entries(file: &[u8]) -> Vec<Entry> {
    let mut entries = Vec::new();
    let mut at = 0;
    while at < file.len() {
        assert_eq!(at % 4, 0, "an entry's place");
        let length = u32_of(file, at) as usize;
        assert_eq!(u32_of(file, at + 4), 32, "the header's length");
        assert_eq!(u16_of(file, at + 8), 0xFFFF, "the type is a number");
        assert_eq!(u16_of(file, at + 12), 0xFFFF, "the name is a number");
        let end = at + 32 + length;
        entries.push(Entry {
            at,
            kind: u16_of(file, at + 10),
            id: u16_of(file, at + 14),
            language: u16_of(file, at + 22),
            data: file[at + 32..end].to_vec(),
        });
        at = end.next_multiple_of(4);
        assert!(file[end..at].iter().all(|byte| *byte == 0), "the gap");
    }
    assert_eq!(at, file.len());
    entries
}

fn entry(file: &[u8], kind: u16) -> Entry {
    let mut found: Vec<Entry> = entries(file)
        .into_iter()
        .filter(|entry| entry.kind == kind)
        .collect();
    assert_eq!(found.len(), 1, "one entry of type {kind}");
    found.remove(0)
}

/// A block of a version resource, its padding checked.
#[derive(Debug)]
struct Block {
    key: String,
    is_text: bool,
    value: Vec<u8>,
    children: Vec<Block>,
}

impl Block {
    fn child(&self, key: &str) -> &Self {
        self.children
            .iter()
            .find(|child| child.key == key)
            .unwrap_or_else(|| panic!("no {key}"))
    }

    /// The value as text, its ending zero removed.
    fn text(&self) -> String {
        assert!(self.is_text, "{} is text", self.key);
        let units: Vec<u16> = self.value.chunks(2).map(|unit| u16_of(unit, 0)).collect();
        let (last, text) = units.split_last().expect("an ending zero");
        assert_eq!(*last, 0);
        String::from_utf16(text).expect("UTF-16")
    }
}

/// The block at the start of `bytes`, and its length.
fn block(bytes: &[u8]) -> (Block, usize) {
    let length = usize::from(u16_of(bytes, 0));
    let bytes = &bytes[..length];
    let is_text = u16_of(bytes, 4) == 1;
    let unit = if is_text { 2 } else { 1 };
    let value_length = usize::from(u16_of(bytes, 2)) * unit;
    let mut key = Vec::new();
    let mut at = 6;
    while u16_of(bytes, at) != 0 {
        key.push(u16_of(bytes, at));
        at += 2;
    }
    at += 2;
    let skip_zeros = |at: usize| {
        let aligned = at.next_multiple_of(4);
        assert!(bytes[at..aligned].iter().all(|byte| *byte == 0));
        aligned
    };
    let mut value = Vec::new();
    if value_length > 0 {
        at = skip_zeros(at);
        value.extend(&bytes[at..at + value_length]);
        at += value_length;
    }
    let mut children = Vec::new();
    while at < length {
        at = skip_zeros(at);
        let (child, child_length) = block(&bytes[at..]);
        children.push(child);
        at += child_length;
    }
    let read = Block {
        key: String::from_utf16(&key).expect("UTF-16"),
        is_text,
        value,
        children,
    };
    (read, length)
}

fn version_of(resources: &Resources<'_>) -> Block {
    let data = entry(&write(resources).expect("written"), RT_VERSION).data;
    let (root, length) = block(&data);
    assert_eq!(length, data.len(), "the root is the whole resource");
    root
}

fn manifest() -> String {
    let entry = entry(&written(), RT_MANIFEST);
    String::from_utf8(entry.data).expect("UTF-8")
}

#[test]
fn the_resource_file_starts_with_an_empty_entry() {
    assert_eq!(written()[..32], EMPTY_ENTRY);
}

#[test]
fn each_resource_is_aligned_to_four_bytes() {
    let file = written();
    let entries = entries(&file);
    assert!(entries.iter().any(|entry| entry.data.len() % 4 != 0));
    assert!(entries.iter().all(|entry| entry.at % 4 == 0));
    let kinds: Vec<(u16, u16)> = entries.iter().map(|entry| (entry.kind, entry.id)).collect();
    assert_eq!(
        kinds,
        [
            (0, 0),
            (RT_ICON, 1),
            (RT_ICON, 2),
            (RT_ICON, 3),
            (RT_GROUP_ICON, 1),
            (RT_VERSION, 1),
            (RT_MANIFEST, 1),
        ]
    );
    assert!(entries[1..].iter().all(|entry| entry.language == 0x0409));
}

#[test]
fn a_header_has_the_documented_bytes() {
    let file = written();
    let manifest = entry(&file, RT_MANIFEST);
    let mut expected = (manifest.data.len() as u32).to_le_bytes().to_vec();
    expected.extend([
        0x20, 0, 0, 0, // the header's length
        0xFF, 0xFF, 24, 0, 0xFF, 0xFF, 1, 0, // type 24, name 1
        0, 0, 0, 0, // the data's version
        0x30, 0, 0x09, 0x04, // the flags and the language
        0, 0, 0, 0, 0, 0, 0, 0, // the version and the characteristics
    ]);
    assert_eq!(file[manifest.at..manifest.at + 32], expected);
}

#[test]
fn the_icon_group_names_each_image() {
    let icon = usual_icon();
    let file = write(&usual(&icon)).expect("written");
    let group = entry(&file, RT_GROUP_ICON).data;
    assert_eq!(
        group,
        [
            0, 0, 1, 0, 3, 0, // three images
            16, 16, 0, 0, 1, 0, 32, 0, 48, 0, 0, 0, 1, 0, //
            48, 48, 0, 0, 1, 0, 32, 0, 61, 0, 0, 0, 2, 0, //
            0, 0, 0, 0, 1, 0, 32, 0, 90, 0, 0, 0, 3, 0,
        ]
    );
    let images: Vec<Vec<u8>> = entries(&file)
        .into_iter()
        .filter(|entry| entry.kind == RT_ICON)
        .map(|entry| entry.data)
        .collect();
    assert_eq!(images, [bitmap(16), png(48, 61), png(256, 90)]);
}

#[test]
fn the_manifest_declares_per_monitor_v2() {
    let manifest = manifest();
    assert!(manifest.contains(
        "<windowsSettings xmlns=\"http://schemas.microsoft.com/SMI/2016/WindowsSettings\">\n      \
         <dpiAwareness>PerMonitorV2</dpiAwareness>\n      <longPathAware>true</longPathAware>\n"
    ));
    assert!(manifest.contains("<supportedOS Id=\"{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}\"/>"));
}

#[test]
fn the_manifest_runs_as_invoker() {
    let manifest = manifest();
    assert!(
        manifest.contains("<requestedExecutionLevel level=\"asInvoker\" uiAccess=\"false\"/>"),
        "{manifest}"
    );
    assert_eq!(manifest.matches("requestedExecutionLevel").count(), 1);
}

/// `assemblyIdentity` is the first element inside `assembly`, as Microsoft's page requires.
#[test]
fn the_manifest_names_the_app_first() {
    assert!(manifest().starts_with(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <assembly xmlns=\"urn:schemas-microsoft-com:asm.v1\" manifestVersion=\"1.0\">\n  \
         <assemblyIdentity type=\"win32\" name=\"my-notes\" version=\"1.2.3.0\"/>\n"
    ));
}

#[test]
fn the_version_block_holds_the_workspace_version() {
    let root = version_of(&usual(&usual_icon()));
    assert_eq!(root.key, "VS_VERSION_INFO");
    let fixed: Vec<u32> = root.value.chunks(4).map(|field| u32_of(field, 0)).collect();
    assert_eq!(
        fixed,
        [
            0xFEEF_04BD,
            0x0001_0000,
            0x0001_0002,
            0x0003_0000,
            0x0001_0002,
            0x0003_0000,
            0x3F,
            0,
            0x0004_0004,
            1,
            0,
            0,
            0,
        ]
    );
    let table = root.child("StringFileInfo").child("040904B0");
    let strings: Vec<(&str, String)> = table
        .children
        .iter()
        .map(|string| (string.key.as_str(), string.text()))
        .collect();
    assert_eq!(
        strings,
        [
            ("FileDescription", "My Notes".to_owned()),
            ("FileVersion", "1.2.3".to_owned()),
            ("InternalName", "my-notes".to_owned()),
            ("OriginalFilename", "my-notes.exe".to_owned()),
            ("ProductName", "My Notes".to_owned()),
            ("ProductVersion", "1.2.3".to_owned()),
        ]
    );
    let translation = root.child("VarFileInfo").child("Translation");
    assert!(!translation.is_text);
    assert_eq!(translation.value, [0x09, 0x04, 0xB0, 0x04]);
}

#[test]
fn a_prerelease_sets_its_flag() {
    let icon = usual_icon();
    for (version, flags) in [("65535.0.1-beta.1", 2), ("65535.0.1+build-7", 0)] {
        let root = version_of(&Resources {
            version,
            ..usual(&icon)
        });
        assert_eq!(u32_of(&root.value, 8), 0xFFFF_0000, "{version}");
        assert_eq!(u32_of(&root.value, 28), flags, "{version}");
        let table = root.child("StringFileInfo").child("040904B0");
        assert_eq!(table.child("ProductVersion").text(), version);
    }
}

#[test]
fn a_hostile_title_is_refused() {
    let icon = usual_icon();
    let too_long = "a".repeat(51);
    for title in [
        "",
        "a\"/><evil",
        "a&b",
        "a\0b",
        "a\nb",
        "a\\b",
        "caf\u{e9}",
        "\u{202e}exe.txt",
        " a",
        &too_long,
    ] {
        let refused = write(&Resources {
            title,
            ..usual(&icon)
        });
        assert_eq!(refused, Err(ResourceError::Title), "{title:?}");
    }
}

#[test]
fn the_longest_title_is_written_whole() {
    let icon = usual_icon();
    let title = "b".repeat(50);
    let root = version_of(&Resources {
        title: &title,
        ..usual(&icon)
    });
    let table = root.child("StringFileInfo").child("040904B0");
    assert_eq!(table.child("FileDescription").text(), title);
    assert_eq!(table.child("ProductName").text(), title);
}

#[test]
fn a_hostile_exe_name_is_refused() {
    let icon = usual_icon();
    let longest = "n".repeat(MAX_EXE_NAME_BYTES);
    let too_long = "n".repeat(MAX_EXE_NAME_BYTES + 1);
    for exe_name in [
        "", "a.b", "a b", "..\\a", "a/b", "a\"b", "\u{e9}", &too_long,
    ] {
        let refused = write(&Resources {
            exe_name,
            ..usual(&icon)
        });
        assert_eq!(refused, Err(ResourceError::ExeName), "{exe_name:?}");
    }
    let accepted = write(&Resources {
        exe_name: &longest,
        ..usual(&icon)
    });
    assert!(accepted.is_ok());
}

#[test]
fn a_malformed_version_is_refused() {
    let icon = usual_icon();
    let refusal = |version: &str| {
        write(&Resources {
            version,
            ..usual(&icon)
        })
        .expect_err("refused")
    };
    let too_long = format!("1.2.3-{}", "a".repeat(MAX_VERSION_BYTES - 5));
    for version in [
        "",
        "1",
        "1.2",
        "1.2.3.4",
        "1..3",
        "+1.2.3",
        "1.+2.3",
        "1.2.3-",
        "1.2.3-a\"b",
        "1.2.3 ",
        &too_long,
    ] {
        assert_eq!(refusal(version), ResourceError::Version, "{version:?}");
    }
    for version in ["65536.0.0", "1.2.99999999999999999999"] {
        assert_eq!(refusal(version), ResourceError::VersionNumber, "{version}");
    }
}

fn icon_refusal(icon: &[u8]) -> &'static str {
    match write(&usual(icon)).expect_err("refused") {
        ResourceError::Icon(reason) => reason,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_truncated_ico_is_refused() {
    let icon = usual_icon();
    for length in 0..icon.len() {
        icon_refusal(&icon[..length]);
    }
    assert_eq!(icon_refusal(&icon[..5]), "is not an icon file");
    assert_eq!(icon_refusal(&icon[..30]), "ends inside its table of images");
    assert_eq!(
        icon_refusal(&icon[..icon.len() - 1]),
        "names an image outside the file"
    );
}

#[test]
fn an_icon_offset_outside_is_refused() {
    let icon = ico(&[(16, bitmap(16))]);
    // The offset, then the length: into the table, past the end, and a sum that overflows 32 bits.
    for (at, value) in [(18, 0), (18, 21), (18, 23), (18, u32::MAX), (14, u32::MAX)] {
        let mut changed = icon.clone();
        changed[at..at + 4].copy_from_slice(&value.to_le_bytes());
        assert_eq!(
            icon_refusal(&changed),
            "names an image outside the file",
            "{at} {value}"
        );
    }
}

#[test]
fn an_icon_over_its_bounds_is_refused() {
    let most = vec![(16, bitmap(16)); MAX_ICON_IMAGES];
    assert!(write(&usual(&ico(&most))).is_ok());
    let more = vec![(16, bitmap(16)); MAX_ICON_IMAGES + 1];
    assert_eq!(icon_refusal(&ico(&more)), "holds more than 64 images");
    assert_eq!(icon_refusal(&ico(&[])), "holds no image");
    let largest = ico(&[(0, png(256, MAX_ICON_BYTES - 22))]);
    assert_eq!(largest.len(), MAX_ICON_BYTES);
    assert!(write(&usual(&largest)).is_ok());
    let larger = ico(&[(0, png(256, MAX_ICON_BYTES - 21))]);
    assert_eq!(icon_refusal(&larger), "is larger than 1 MiB");
}

#[test]
fn an_icon_image_must_match_its_entry() {
    let wrong_size = "holds an image of another size than its table says";
    assert_eq!(icon_refusal(&ico(&[(32, png(48, 60))])), wrong_size);
    assert_eq!(icon_refusal(&ico(&[(0, png(48, 60))])), wrong_size);
    assert_eq!(icon_refusal(&ico(&[(32, bitmap(16))])), wrong_size);
    // One side alone: a PNG's width, then its height.
    for at in [19, 23] {
        let mut oblong = png(48, 60);
        oblong[at] = 47;
        assert_eq!(icon_refusal(&ico(&[(48, oblong)])), wrong_size, "{at}");
    }
    let no_image = "holds an image that is no PNG or bitmap";
    assert_eq!(icon_refusal(&ico(&[(16, b"<svg/>".to_vec())])), no_image);
    assert_eq!(icon_refusal(&ico(&[(16, Vec::new())])), no_image);
    let mut odd = bitmap(16);
    odd[8] = 31;
    assert_eq!(icon_refusal(&ico(&[(16, odd)])), no_image);
}

/// No run of changed bytes in an icon makes the writer panic, or write a file that breaks the
/// format.
#[test]
fn a_damaged_icon_never_breaks_the_file() {
    let icon = usual_icon();
    for start in 0..icon.len() {
        for value in [0x00, 0x80, 0xFF] {
            for width in [1, 2, 4] {
                let mut changed = icon.clone();
                let end = (start + width).min(changed.len());
                changed[start..end].fill(value);
                if let Ok(file) = write(&usual(&changed)) {
                    assert_eq!(entries(&file).len(), 7);
                }
            }
        }
    }
}

#[test]
fn no_refusal_quotes_a_value() {
    let icon = usual_icon();
    let refused = write(&Resources {
        title: "secret<",
        ..usual(&icon)
    })
    .expect_err("refused");
    assert!(!refused.to_string().contains("secret"));
    assert_eq!(
        ResourceError::Icon("is not an icon file").to_string(),
        "icon.ico is not an icon file"
    );
}

#[test]
fn an_absurd_image_size_is_refused() {
    let no_image = "holds an image that is no PNG or bitmap";
    let with = |mut image: Vec<u8>, at: usize, value: [u8; 4]| {
        image[at..at + 4].copy_from_slice(&value);
        icon_refusal(&ico(&[(0, image)]))
    };
    assert!(write(&usual(&ico(&[(0, bitmap(256))]))).is_ok());
    for width in [257, 0x8000_0000_u32, u32::MAX] {
        assert_eq!(with(bitmap(256), 4, width.to_le_bytes()), no_image);
    }
    for height in [514, (-512_i32).cast_unsigned(), 0x8000_0000] {
        assert_eq!(with(bitmap(256), 8, height.to_le_bytes()), no_image);
    }
    for side in [16, 20] {
        let negative = 0x8000_0000_u32.to_be_bytes();
        assert_eq!(with(png(256, 60), side, negative), no_image, "{side}");
    }
}

#[test]
fn debug_prints_lengths_only() {
    let icon = usual_icon();
    let expected = format!(
        "Resources {{ icon_bytes: {}, title_bytes: 8, exe_name_bytes: 8, version_bytes: 5 }}",
        icon.len()
    );
    assert_eq!(format!("{:?}", usual(&icon)), expected);
}
