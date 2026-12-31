//! Parser APK mandiri: membaca `AndroidManifest.xml` (binary XML / AXML) dan
//! mengambil package name + activity peluncur + label.
//!
//! Tidak butuh `aapt`/`aapt2` atau Java. Cukup tabel string pool, resource map,
//! dan event start/end element dari format AXML.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use anyhow::{anyhow, bail, Context, Result};

const RES_STRING_POOL_TYPE: u16 = 0x0001;
const RES_XML_TYPE: u16 = 0x0003;
const RES_XML_START_ELEMENT_TYPE: u16 = 0x0102;
const RES_XML_END_ELEMENT_TYPE: u16 = 0x0103;
const RES_XML_RESOURCE_MAP_TYPE: u16 = 0x0180;

const UTF8_FLAG: u32 = 0x0000_0100;
const NO_INDEX: u32 = 0xFFFF_FFFF;
const TYPE_STRING: u8 = 0x03;
const TYPE_INT_DEC: u8 = 0x10;
const TYPE_INT_HEX: u8 = 0x11;
const TYPE_INT_BOOLEAN: u8 = 0x12;

// Resource ID framework Android untuk atribut yang kita butuhkan.
const ATTR_ANDROID_LABEL: u32 = 0x0101_0001;
const ATTR_ANDROID_NAME: u32 = 0x0101_0003;
const ATTR_ANDROID_TARGET_ACTIVITY: u32 = 0x0101_0202;

const MAX_MANIFEST_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApkInfo {
    pub package: String,
    /// Nama kelas lengkap activity peluncur, mis. `com.example.MainActivity`.
    pub launch_activity: Option<String>,
    /// Label aplikasi (hanya jika berupa string literal, bukan referensi resource).
    pub label: Option<String>,
}

impl ApkInfo {
    /// Komponen siap pakai untuk `am start -n`, mis. `com.example/.MainActivity`.
    pub fn component(&self) -> Option<String> {
        self.launch_activity
            .as_ref()
            .map(|activity| format!("{}/{}", self.package, activity))
    }
}

/// Baca APK (file zip) dan parse manifest-nya.
pub fn parse_apk(path: &Path) -> Result<ApkInfo> {
    let file = File::open(path).with_context(|| format!("could not open {}", path.display()))?;
    let mut zip = zip::ZipArchive::new(file)
        .with_context(|| format!("not a valid APK/zip file: {}", path.display()))?;
    let mut entry = zip
        .by_name("AndroidManifest.xml")
        .context("APK has no AndroidManifest.xml")?;
    if entry.size() > MAX_MANIFEST_BYTES {
        bail!("AndroidManifest.xml is too large ({} bytes)", entry.size());
    }
    let mut data = Vec::with_capacity(entry.size().min(MAX_MANIFEST_BYTES) as usize);
    entry
        .by_ref()
        .take(MAX_MANIFEST_BYTES + 1)
        .read_to_end(&mut data)?;
    if data.len() as u64 > MAX_MANIFEST_BYTES {
        bail!("AndroidManifest.xml is too large");
    }
    parse_manifest(&data)
}

/// Parse isi biner `AndroidManifest.xml`.
pub fn parse_manifest(data: &[u8]) -> Result<ApkInfo> {
    let root = parse_axml(data)?;
    extract_info(&root)
}

fn u16_at(data: &[u8], offset: usize) -> Option<u16> {
    data.get(offset..offset + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
}

fn u32_at(data: &[u8], offset: usize) -> Option<u32> {
    data.get(offset..offset + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

#[derive(Debug)]
struct Attr {
    name: String,
    value: Option<String>,
}

#[derive(Debug)]
struct Elem {
    name: String,
    attrs: Vec<Attr>,
    children: Vec<Elem>,
}

impl Elem {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|a| a.name == name)
            .and_then(|a| a.value.as_deref())
    }

    fn child(&self, name: &str) -> Option<&Elem> {
        self.children.iter().find(|c| c.name == name)
    }
}

fn read_len8(data: &[u8], pos: &mut usize) -> Result<usize> {
    let first = *data.get(*pos).ok_or_else(|| anyhow!("string pool is truncated"))? as usize;
    *pos += 1;
    if first & 0x80 != 0 {
        let second = *data.get(*pos).ok_or_else(|| anyhow!("string pool is truncated"))? as usize;
        *pos += 1;
        Ok(((first & 0x7f) << 8) | second)
    } else {
        Ok(first)
    }
}

fn read_len16(data: &[u8], pos: &mut usize) -> Result<usize> {
    let first = u16_at(data, *pos).ok_or_else(|| anyhow!("string pool is truncated"))? as usize;
    *pos += 2;
    if first & 0x8000 != 0 {
        let second = u16_at(data, *pos).ok_or_else(|| anyhow!("string pool is truncated"))? as usize;
        *pos += 2;
        Ok(((first & 0x7fff) << 16) | second)
    } else {
        Ok(first)
    }
}

fn decode_pool_string(data: &[u8], utf8: bool) -> Result<String> {
    let mut pos = 0usize;
    if utf8 {
        let _utf16_len = read_len8(data, &mut pos)?;
        let byte_len = read_len8(data, &mut pos)?;
        let end = pos
            .checked_add(byte_len)
            .filter(|end| *end <= data.len())
            .ok_or_else(|| anyhow!("UTF-8 string is outside the chunk bounds"))?;
        Ok(String::from_utf8_lossy(&data[pos..end]).into_owned())
    } else {
        let char_len = read_len16(data, &mut pos)?;
        let byte_len = char_len
            .checked_mul(2)
            .ok_or_else(|| anyhow!("UTF-16 string length overflow"))?;
        let end = pos
            .checked_add(byte_len)
            .filter(|end| *end <= data.len())
            .ok_or_else(|| anyhow!("UTF-16 string is outside the chunk bounds"))?;
        let units: Vec<u16> = data[pos..end]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        Ok(String::from_utf16_lossy(&units))
    }
}

fn parse_string_pool(
    data: &[u8],
    chunk_start: usize,
    header_size: usize,
    chunk_size: usize,
) -> Result<Vec<String>> {
    let chunk_end = chunk_start + chunk_size;
    // ResStringPool_header = ResChunk_header (8 byte) + 5 field u32.
    let fields = chunk_start + 8;
    let string_count = u32_at(data, fields).ok_or_else(|| anyhow!("string pool is truncated"))? as usize;
    let _style_count = u32_at(data, fields + 4).ok_or_else(|| anyhow!("string pool is truncated"))?;
    let flags = u32_at(data, fields + 8).ok_or_else(|| anyhow!("string pool is truncated"))?;
    let strings_start =
        u32_at(data, fields + 12).ok_or_else(|| anyhow!("string pool is truncated"))? as usize;
    let utf8 = flags & UTF8_FLAG != 0;

    // Offset array tepat setelah header string pool.
    let offsets_start = chunk_start + header_size;
    if offsets_start + string_count.saturating_mul(4) > chunk_end {
        bail!("invalid string pool offset table");
    }
    let data_base = chunk_start
        .checked_add(strings_start)
        .filter(|b| *b <= chunk_end)
        .ok_or_else(|| anyhow!("stringsStart is outside the chunk"))?;

    let mut strings = Vec::with_capacity(string_count.min(4096));
    for i in 0..string_count {
        let offset = u32_at(data, offsets_start + i * 4).unwrap() as usize;
        let start = data_base
            .checked_add(offset)
            .filter(|s| *s < chunk_end)
            .ok_or_else(|| anyhow!("string offset is outside the chunk"))?;
        strings.push(decode_pool_string(&data[start..chunk_end], utf8)?);
    }
    Ok(strings)
}

fn attr_name_from_res_id(res_id: u32) -> Option<&'static str> {
    match res_id {
        ATTR_ANDROID_NAME => Some("name"),
        ATTR_ANDROID_LABEL => Some("label"),
        ATTR_ANDROID_TARGET_ACTIVITY => Some("targetActivity"),
        _ => None,
    }
}

fn parse_start_element(
    data: &[u8],
    chunk_pos: usize,
    header_size: usize,
    strings: &[String],
    res_map: &[u32],
) -> Result<Elem> {
    // ResXMLTree_node (16 byte) diikuti ResXMLTree_attrExt.
    let node = chunk_pos + header_size;
    if node + 20 > data.len() {
        bail!("start element is truncated");
    }
    let name_idx = u32_at(data, node + 4).unwrap();
    let attr_start = u16_at(data, node + 8).unwrap() as usize;
    let attr_size = u16_at(data, node + 10).unwrap() as usize;
    let attr_count = u16_at(data, node + 12).unwrap() as usize;

    let name = strings
        .get(name_idx as usize)
        .cloned()
        .ok_or_else(|| anyhow!("element name is outside the string pool"))?;

    let mut attrs = Vec::with_capacity(attr_count);
    let attrs_base = node
        .checked_add(attr_start)
        .ok_or_else(|| anyhow!("attribute offset overflow"))?;
    for i in 0..attr_count {
        if attr_size < 20 {
            bail!("invalid attribute size ({attr_size})");
        }
        let a = attrs_base + i * attr_size;
        if a + 20 > data.len() {
            bail!("start element attributes are truncated");
        }
        let attr_name_idx = u32_at(data, a + 4).unwrap();
        let raw_idx = u32_at(data, a + 8).unwrap();
        let data_type = data[a + 15];
        let value_data = u32_at(data, a + 16).unwrap();

        let attr_name = match strings
            .get(attr_name_idx as usize)
            .filter(|s| !s.is_empty())
        {
            Some(s) => s.clone(),
            None => res_map
                .get(attr_name_idx as usize)
                .copied()
                .and_then(attr_name_from_res_id)
                .unwrap_or_default()
                .to_string(),
        };
        if attr_name.is_empty() {
            continue;
        }

        let value = if raw_idx != NO_INDEX {
            strings.get(raw_idx as usize).cloned()
        } else {
            match data_type {
                TYPE_STRING => strings.get(value_data as usize).cloned(),
                TYPE_INT_BOOLEAN => {
                    Some(if value_data != 0 { "true" } else { "false" }.to_string())
                }
                TYPE_INT_DEC => Some((value_data as i32).to_string()),
                TYPE_INT_HEX => Some(format!("0x{value_data:x}")),
                _ => None,
            }
        };
        attrs.push(Attr {
            name: attr_name,
            value,
        });
    }

    Ok(Elem {
        name,
        attrs,
        children: Vec::new(),
    })
}

fn parse_axml(data: &[u8]) -> Result<Elem> {
    if data.len() < 8 {
        bail!("AndroidManifest.xml is too short");
    }
    let root_type = u16_at(data, 0).unwrap();
    if root_type != RES_XML_TYPE {
        bail!(
            "not binary XML (chunk type 0x{root_type:04x}, expected 0x{RES_XML_TYPE:04x})"
        );
    }
    let xml_header_size = u16_at(data, 2).unwrap() as usize;
    let mut pos = if xml_header_size >= 8 { xml_header_size } else { 8 };

    let mut strings: Vec<String> = Vec::new();
    let mut res_map: Vec<u32> = Vec::new();
    let mut stack: Vec<Elem> = Vec::new();
    let mut root: Option<Elem> = None;

    while pos + 8 <= data.len() {
        let ctype = u16_at(data, pos).unwrap();
        let header_size = u16_at(data, pos + 2).unwrap() as usize;
        let chunk_size = u32_at(data, pos + 4).unwrap() as usize;
        if chunk_size < 8 || header_size < 8 || header_size > chunk_size || pos + chunk_size > data.len() {
            bail!("invalid XML chunk at offset {pos}");
        }
        match ctype {
            RES_STRING_POOL_TYPE => {
                strings = parse_string_pool(data, pos, header_size, chunk_size)?;
            }
            RES_XML_RESOURCE_MAP_TYPE => {
                let mut p = pos + header_size;
                let end = pos + chunk_size;
                while p + 4 <= end {
                    res_map.push(u32_at(data, p).unwrap());
                    p += 4;
                }
            }
            RES_XML_START_ELEMENT_TYPE => {
                let elem = parse_start_element(data, pos, header_size, &strings, &res_map)?;
                stack.push(elem);
            }
            RES_XML_END_ELEMENT_TYPE => {
                let Some(elem) = stack.pop() else {
                    bail!("end element without a start element");
                };
                match stack.last_mut() {
                    Some(parent) => parent.children.push(elem),
                    None => {
                        if root.is_some() {
                            bail!("manifest has more than one root element");
                        }
                        root = Some(elem);
                    }
                }
            }
            _ => {} // namespace / CDATA: tidak dibutuhkan
        }
        pos += chunk_size;
    }

    if !stack.is_empty() {
        bail!("manifest ended before all elements were closed");
    }
    root.ok_or_else(|| anyhow!("manifest has no root element"))
}

fn normalize_activity(package: &str, name: &str) -> String {
    if let Some(rest) = name.strip_prefix('.') {
        format!("{package}.{rest}")
    } else if name.contains('.') {
        name.to_string()
    } else {
        format!("{package}.{name}")
    }
}

fn is_launcher_activity(activity: &Elem) -> bool {
    activity
        .children
        .iter()
        .filter(|c| c.name == "intent-filter")
        .any(|filter| {
            let has_main = filter.children.iter().any(|c| {
                c.name == "action" && c.attr("name") == Some("android.intent.action.MAIN")
            });
            let has_launcher = filter.children.iter().any(|c| {
                c.name == "category"
                    && c.attr("name") == Some("android.intent.category.LAUNCHER")
            });
            has_main && has_launcher
        })
}

fn extract_info(root: &Elem) -> Result<ApkInfo> {
    if root.name != "manifest" {
        bail!("root element is not <manifest> (got <{}>)", root.name);
    }
    let package = root
        .attr("package")
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("'package' attribute not found in <manifest>"))?
        .to_string();

    let mut launch_activity = None;
    let mut label = None;

    if let Some(app) = root.child("application") {
        let app_enabled = app.attr("enabled") != Some("false");
        label = app
            .attr("label")
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        for child in &app.children {
            if !app_enabled || (child.name != "activity" && child.name != "activity-alias") {
                continue;
            }
            // Komponen dengan android:enabled="false" tidak bisa diluncurkan.
            if child.attr("enabled") == Some("false") {
                continue;
            }
            if !is_launcher_activity(child) {
                continue;
            }
            if let Some(name) = child.attr("name").filter(|s| !s.is_empty()) {
                launch_activity = Some(normalize_activity(&package, name));
                if label.is_none() {
                    label = child
                        .attr("label")
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                }
                break;
            }
        }
    }

    Ok(ApkInfo {
        package,
        launch_activity,
        label,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---- Pembuat AXML minimal untuk test ----

    struct AxmlBuilder {
        strings: Vec<String>,
        res_map: Vec<u32>,
        body: Vec<u8>,
    }

    impl AxmlBuilder {
        fn new() -> Self {
            Self {
                strings: Vec::new(),
                res_map: Vec::new(),
                body: Vec::new(),
            }
        }

        fn string(&mut self, s: &str) -> u32 {
            if let Some(i) = self.strings.iter().position(|x| x == s) {
                return i as u32;
            }
            self.strings.push(s.to_string());
            (self.strings.len() - 1) as u32
        }

        fn attr_name(&mut self, s: &str, res_id: Option<u32>) -> u32 {
            let idx = self.string(s);
            if let Some(id) = res_id {
                while self.res_map.len() <= idx as usize {
                    self.res_map.push(0);
                }
                self.res_map[idx as usize] = id;
            }
            idx
        }

        fn start(&mut self, name: &str, attrs: &[(u32, u32, u32)]) {
            // attrs: (name_idx, raw_idx, value_idx)
            // - string: raw_idx = NO_INDEX dan value_idx = index string (dataType STRING)
            // - boolean: raw_idx = NO_INDEX dan value_idx = 0/1 (dataType INT_BOOLEAN)
            // - atau raw_idx menunjuk string mentah
            let name_idx = self.string(name);
            let mut chunk = Vec::new();
            chunk.extend(0x0102u16.to_le_bytes());
            chunk.extend(16u16.to_le_bytes());
            chunk.extend((36 + 20 * attrs.len() as u32).to_le_bytes());
            chunk.extend(0u32.to_le_bytes()); // lineNumber
            chunk.extend(NO_INDEX.to_le_bytes()); // comment
            chunk.extend(NO_INDEX.to_le_bytes()); // ns
            chunk.extend(name_idx.to_le_bytes());
            chunk.extend(20u16.to_le_bytes()); // attributeStart
            chunk.extend(20u16.to_le_bytes()); // attributeSize
            chunk.extend((attrs.len() as u16).to_le_bytes());
            chunk.extend(0u16.to_le_bytes()); // idIndex
            chunk.extend(0u16.to_le_bytes()); // classIndex
            chunk.extend(0u16.to_le_bytes()); // styleIndex
            for (name, raw, value) in attrs {
                let (raw_out, data_type, data_out) = if *raw == NO_INDEX {
                    (
                        NO_INDEX,
                        TYPE_INT_BOOLEAN,
                        if *value == 0 { 0 } else { 0xFFFF_FFFF },
                    )
                } else {
                    (*raw, TYPE_STRING, *value)
                };
                chunk.extend(NO_INDEX.to_le_bytes()); // ns
                chunk.extend(name.to_le_bytes());
                chunk.extend(raw_out.to_le_bytes());
                chunk.extend(8u16.to_le_bytes()); // typedValue.size
                chunk.push(0); // res0
                chunk.push(data_type);
                chunk.extend(data_out.to_le_bytes());
            }
            self.body.extend(chunk);
        }

        fn end(&mut self, name: &str) {
            let name_idx = self.string(name);
            self.body.extend(0x0103u16.to_le_bytes());
            self.body.extend(16u16.to_le_bytes());
            self.body.extend(24u32.to_le_bytes());
            self.body.extend(0u32.to_le_bytes());
            self.body.extend(NO_INDEX.to_le_bytes());
            self.body.extend(NO_INDEX.to_le_bytes());
            self.body.extend(name_idx.to_le_bytes());
        }

        fn finish(self) -> Vec<u8> {
            // String pool UTF-8
            let mut pool_data = Vec::new();
            let mut offsets = Vec::new();
            for s in &self.strings {
                offsets.push(pool_data.len() as u32);
                let bytes = s.as_bytes();
                assert!(bytes.len() < 0x80, "test string is too long");
                pool_data.push(bytes.len() as u8); // utf16 length (ASCII)
                pool_data.push(bytes.len() as u8); // utf8 byte length
                pool_data.extend_from_slice(bytes);
                pool_data.push(0);
            }
            while pool_data.len() % 4 != 0 {
                pool_data.push(0);
            }
            let strings_start = 28 + 4 * self.strings.len() as u32;
            let pool_size = strings_start + pool_data.len() as u32;

            let mut pool = Vec::new();
            pool.extend(RES_STRING_POOL_TYPE.to_le_bytes());
            pool.extend(28u16.to_le_bytes());
            pool.extend(pool_size.to_le_bytes());
            pool.extend((self.strings.len() as u32).to_le_bytes());
            pool.extend(0u32.to_le_bytes()); // styleCount
            pool.extend(UTF8_FLAG.to_le_bytes());
            pool.extend(strings_start.to_le_bytes());
            pool.extend(0u32.to_le_bytes()); // stylesStart
            for o in &offsets {
                pool.extend(o.to_le_bytes());
            }
            pool.extend(&pool_data);

            // Resource map
            let mut map = Vec::new();
            if !self.res_map.is_empty() {
                map.extend(RES_XML_RESOURCE_MAP_TYPE.to_le_bytes());
                map.extend(8u16.to_le_bytes());
                map.extend((8 + 4 * self.res_map.len() as u32).to_le_bytes());
                for id in &self.res_map {
                    map.extend(id.to_le_bytes());
                }
            }

            let total = 8 + pool.len() + map.len() + self.body.len();
            let mut out = Vec::with_capacity(total);
            out.extend(RES_XML_TYPE.to_le_bytes());
            out.extend(8u16.to_le_bytes());
            out.extend((total as u32).to_le_bytes());
            out.extend(pool);
            out.extend(map);
            out.extend(self.body);
            out
        }
    }

    const ATTR_ANDROID_ENABLED: u32 = 0x0101_000e;

    fn demo_manifest(with_enabled_launcher: bool) -> Vec<u8> {
        let mut b = AxmlBuilder::new();
        let package_attr = b.string("package");
        let pkg_val = b.string("com.example.demo");
        let label_attr = b.attr_name("label", Some(ATTR_ANDROID_LABEL));
        let label_val = b.string("Demo App");
        let name_attr = b.attr_name("name", Some(ATTR_ANDROID_NAME));
        let enabled_attr = b.attr_name("enabled", Some(ATTR_ANDROID_ENABLED));
        let alias_val = b.string(".DisabledLauncher");
        let activity_val = b.string(".MainActivity");
        let action_val = b.string("android.intent.action.MAIN");
        let category_val = b.string("android.intent.category.LAUNCHER");
        let other_action_val = b.string("android.intent.action.VIEW");

        b.start("manifest", &[(package_attr, pkg_val, pkg_val)]);
        b.start("application", &[(label_attr, label_val, label_val)]);

        // activity-alias dengan enabled=false di urutan pertama: harus dilewati.
        b.start(
            "activity-alias",
            &[
                (name_attr, alias_val, alias_val),
                (enabled_attr, NO_INDEX, 0),
            ],
        );
        b.start("intent-filter", &[]);
        b.start("action", &[(name_attr, action_val, action_val)]);
        b.end("action");
        b.start("category", &[(name_attr, category_val, category_val)]);
        b.end("category");
        b.end("intent-filter");
        b.end("activity-alias");

        if with_enabled_launcher {
            b.start(
                "activity",
                &[
                    (name_attr, activity_val, activity_val),
                    (enabled_attr, NO_INDEX, 1), // android:enabled="true"
                ],
            );
            b.start("intent-filter", &[]);
            b.start("action", &[(name_attr, action_val, action_val)]);
            b.end("action");
            b.start("category", &[(name_attr, category_val, category_val)]);
            b.end("category");
            b.end("intent-filter");
            b.end("activity");
        } else {
            // Activity tanpa launcher (hanya VIEW).
            b.start("activity", &[(name_attr, activity_val, activity_val)]);
            b.start("intent-filter", &[]);
            b.start("action", &[(name_attr, other_action_val, other_action_val)]);
            b.end("action");
            b.end("intent-filter");
            b.end("activity");
        }
        b.end("application");
        b.end("manifest");
        b.finish()
    }

    #[test]
    fn parses_manifest_with_launcher() {
        let info = parse_manifest(&demo_manifest(true)).unwrap();
        assert_eq!(info.package, "com.example.demo");
        // activity-alias yang disabled di urutan pertama harus dilewati.
        assert_eq!(
            info.launch_activity.as_deref(),
            Some("com.example.demo.MainActivity")
        );
        assert_eq!(info.label.as_deref(), Some("Demo App"));
        assert_eq!(
            info.component().as_deref(),
            Some("com.example.demo/com.example.demo.MainActivity")
        );
    }

    #[test]
    fn manifest_without_launcher_still_has_package() {
        let info = parse_manifest(&demo_manifest(false)).unwrap();
        assert_eq!(info.package, "com.example.demo");
        // Satu-satunya komponen launcher (activity-alias) disabled → tidak ada.
        assert_eq!(info.launch_activity, None);
        assert_eq!(info.component(), None);
    }

    #[test]
    fn normalizes_activity_names() {
        assert_eq!(normalize_activity("a.b", ".Main"), "a.b.Main");
        assert_eq!(normalize_activity("a.b", "Main"), "a.b.Main");
        assert_eq!(normalize_activity("a.b", "a.b.ui.Main"), "a.b.ui.Main");
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse_manifest(b"").is_err());
        assert!(parse_manifest(b"not axml at all").is_err());
        let mut truncated = demo_manifest(true);
        truncated.truncate(truncated.len() / 2);
        assert!(parse_manifest(&truncated).is_err());
    }

    /// Test opsional terhadap APK nyata:
    /// `TINYXDROID_TEST_APK=/path/app.apk cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn parses_external_apk() {
        let path = std::env::var("TINYXDROID_TEST_APK").expect("set TINYXDROID_TEST_APK");
        let info = parse_apk(Path::new(&path)).unwrap();
        println!("{info:#?}");
        assert!(!info.package.is_empty());
    }
}
