//! 命名用户皮肤预设：与 Electron `archive/electron-ts:src/main/skinFiles.ts` 共用磁盘口径。
//!
//! `userData/skins/index.json` 只放摘要；每槽 `<id>/skin.json + background-*`。
//! 旧 `custom:` / `current` 迁移只复制不删除，索引最后原子提交。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

const INDEX_VERSION: i64 = 1;

/// 皮肤预设读写的失败原因（TD-12）。
///
/// IPC 边界（`ipc::shell` 的 `skin-preset-*`）一律回 `reply::write()`（错误码 `write`，前端依赖），
/// 这里的 `Display` 只进日志，文本与改造前的错误串逐字相同。
#[derive(Debug, thiserror::Error)]
pub enum SkinPresetError {
    #[error("invalid name")]
    InvalidName,
    #[error("json too big")]
    JsonTooBig,
    #[error("invalid json")]
    InvalidJson,
    #[error("invalid id")]
    InvalidId,
    #[error("invalid index")]
    InvalidIndex,
    #[error("invalid image")]
    InvalidImage,
    #[error("not found")]
    NotFound,
    #[error("could not allocate skin preset id")]
    IdExhausted,
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Fs(#[from] hm_data::fs::FsError),
}

type SkinResult<T> = Result<T, SkinPresetError>;
const JSON_MAX_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserSkinPreset {
    pub id: String,
    pub name: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserSkinIndex {
    pub schema_version: i64,
    pub presets: Vec<UserSkinPreset>,
}

#[derive(Debug, Clone, Serialize)]
pub struct UserSkinSelection {
    pub preset: UserSkinPreset,
    pub json: String,
    pub image: String,
}

fn root(user_data: &Path) -> PathBuf {
    crate::paths::skins_dir(user_data)
}

fn index_path(user_data: &Path) -> PathBuf {
    root(user_data).join("index.json")
}

fn valid_id(id: &str) -> bool {
    let mut chars = id.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    id.len() <= 48
        && first.is_ascii_lowercase()
        && first.is_ascii_alphanumeric()
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn clean_name(name: &str) -> SkinResult<String> {
    let out: String = name
        .chars()
        .filter(|c| !c.is_control())
        .take(64)
        .collect::<String>()
        .trim()
        .to_string();
    (!out.is_empty())
        .then_some(out)
        .ok_or(SkinPresetError::InvalidName)
}

fn clean_json(text: &str) -> SkinResult<String> {
    if text.len() > JSON_MAX_BYTES {
        return Err(SkinPresetError::JsonTooBig);
    }
    let value: Value = serde_json::from_str(text)?;
    if !value.is_object() {
        return Err(SkinPresetError::InvalidJson);
    }
    serde_json::to_string_pretty(&value).map_err(SkinPresetError::from)
}

fn slot(user_data: &Path, id: &str) -> SkinResult<PathBuf> {
    valid_id(id)
        .then(|| root(user_data).join(id))
        .ok_or(SkinPresetError::InvalidId)
}

fn write_index(user_data: &Path, index: &UserSkinIndex) -> SkinResult<()> {
    std::fs::create_dir_all(root(user_data))?;
    let body = serde_json::to_vec_pretty(index)?;
    hm_data::fs::write_file_atomic(
        &index_path(user_data),
        &body,
        hm_data::fs::AtomicWriteOptions::fast(),
    )
    .map_err(SkinPresetError::from)
}

fn load_index(user_data: &Path) -> SkinResult<UserSkinIndex> {
    let bytes = std::fs::read(index_path(user_data))?;
    let mut index: UserSkinIndex = serde_json::from_slice(&bytes)?;
    if index.schema_version != INDEX_VERSION {
        return Err(SkinPresetError::InvalidIndex);
    }
    let mut ids = std::collections::BTreeSet::new();
    for preset in &mut index.presets {
        if !valid_id(&preset.id) || !ids.insert(preset.id.clone()) {
            return Err(SkinPresetError::InvalidIndex);
        }
        preset.name = clean_name(&preset.name)?;
    }
    Ok(index)
}

fn image_ext(path: &Path) -> Option<String> {
    let ext = path.extension()?.to_string_lossy().to_ascii_lowercase();
    ["png", "jpg", "jpeg", "webp"]
        .contains(&ext.as_str())
        .then_some(ext)
}

fn decode_file_url(url: &str) -> Option<PathBuf> {
    let raw = url.strip_prefix("file://")?;
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    let text = String::from_utf8(out).ok()?;
    // Windows 上 `file:///C:/…` 解出来是 `/C:/…`，得去掉前导斜杠；别的平台原样保留
    // （影子绑定而非 `let mut`：否则非 Windows 目标上那个 `mut` 无人使用）。
    #[cfg(windows)]
    let text = {
        let mut text = text;
        if text.starts_with('/') && text.as_bytes().get(2) == Some(&b':') {
            text.remove(0);
        }
        text
    };
    Some(PathBuf::from(text))
}

pub fn file_url(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let mut out = String::from("file://");
    if path.is_absolute() && !text.starts_with('/') {
        // Windows 盘符路径必须是 file:///C:/...；file://C:/... 会把 C 当作主机名。
        out.push('/');
    }
    for (i, seg) in text.split('/').enumerate() {
        if i > 0 {
            out.push('/');
        }
        for ch in seg.chars() {
            if ch.is_ascii_alphanumeric() || "-_.~!*'()".contains(ch) {
                out.push(ch);
            } else if ch == ':' && i == 0 {
                out.push(':');
            } else {
                let mut buf = [0u8; 4];
                for b in ch.encode_utf8(&mut buf).as_bytes() {
                    out.push_str(&format!("%{b:02X}"));
                }
            }
        }
    }
    out
}

fn rewrite_image(text: &str, image: &str) -> SkinResult<String> {
    let mut value: Value = serde_json::from_str(text)?;
    for section in ["surface", "overlay"] {
        if let Some(src) = value
            .get_mut(section)
            .and_then(|v| v.get_mut("image"))
            .and_then(|v| v.get_mut("src"))
        {
            *src = Value::from(image);
        }
    }
    serde_json::to_string_pretty(&value).map_err(SkinPresetError::from)
}

/// 槽里 `skin.json` 记录的那张底图（CR-42）：优先 `surface.image.src`，再 `overlay.image.src`。
///
/// 只认槽目录**内**、按文件名找得到的图片——`src` 指到槽外（手改过的 skin.json）一律不用。
/// 找不到（没记录 / 记录的图已被删）时回落目录里的任意一张，保持旧行为。
fn recorded_image(dir: &Path, json: &str) -> Option<PathBuf> {
    let value: Value = serde_json::from_str(json).ok()?;
    ["surface", "overlay"].iter().find_map(|section| {
        let src = value.get(section)?.get("image")?.get("src")?.as_str()?;
        let name = decode_file_url(src)?.file_name()?.to_os_string();
        let candidate = dir.join(name);
        (candidate.is_file()
            && image_ext(&candidate).is_some()
            && candidate.file_name().and_then(|n| n.to_str()) != Some("skin.json"))
        .then_some(candidate)
    })
}

/// 槽里当前生效的底图：`skin.json` 记录的那张，缺失时回落目录里的第一张。
fn slot_image(dir: &Path, json: Option<&str>) -> Option<PathBuf> {
    json.and_then(|j| recorded_image(dir, j))
        .or_else(|| first_image(dir))
}

fn first_image(dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.file_name().and_then(|n| n.to_str()) != Some("skin.json") && image_ext(p).is_some()
        })
}

fn legacy_id(preset: &str) -> String {
    let source = preset.strip_prefix("custom:").unwrap_or("migrated");
    let mut out = String::new();
    let mut dash = false;
    for c in source.to_ascii_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
        if out.len() >= 48 {
            break;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if valid_id(&out) {
        out
    } else {
        "migrated".to_string()
    }
}

fn unused_id(user_data: &Path, preferred: &str, salt: u64) -> SkinResult<String> {
    if !slot(user_data, preferred)?.exists() {
        return Ok(preferred.to_string());
    }
    for n in 0..1000_u32 {
        let suffix = if n == 0 {
            format!("-{salt:x}")
        } else {
            format!("-{salt:x}-{n}")
        };
        let keep = 48_usize.saturating_sub(suffix.len()).max(1);
        let base = preferred
            .get(..preferred.len().min(keep))
            .unwrap_or("migrated")
            .trim_end_matches('-');
        let candidate = format!("{base}{suffix}");
        if valid_id(&candidate) && !slot(user_data, &candidate)?.exists() {
            return Ok(candidate);
        }
    }
    Err(SkinPresetError::IdExhausted)
}

/// 首次读时迁移旧数据。失败前不会生成索引，且不会删除 `skins/current`。
pub fn ensure_index(
    user_data: &Path,
    legacy_preset: &str,
    legacy_json: &str,
    legacy_image: &str,
    now: i64,
) -> SkinResult<UserSkinIndex> {
    if index_path(user_data).exists() {
        return load_index(user_data);
    }
    let mut index = UserSkinIndex {
        schema_version: INDEX_VERSION,
        presets: Vec::new(),
    };
    let old_image = decode_file_url(legacy_image);
    let current = root(user_data).join("current");
    let should_migrate = legacy_preset.starts_with("custom:")
        || old_image.as_ref().is_some_and(|p| p.starts_with(&current));
    let mut created: Option<PathBuf> = None;
    let result = (|| {
        if should_migrate {
            // index 缺失时可能残留上次提交前创建的完整槽；冲突时另开槽，
            // 避免覆盖并在失败回滚时误删用户已有目录。
            let id = unused_id(user_data, &legacy_id(legacy_preset), now.unsigned_abs())?;
            let dir = slot(user_data, &id)?;
            created = Some(dir.clone());
            std::fs::create_dir_all(&dir)?;
            let json = clean_json(if legacy_json.trim().is_empty() {
                "{}"
            } else {
                legacy_json
            })?;
            let parsed: Value = serde_json::from_str(&json)?;
            let name = parsed
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map_or_else(|| id.clone(), str::to_string);
            let mut image_url = String::new();
            if let Some(source) = old_image.filter(|p| p.exists()) {
                if let Some(ext) = image_ext(&source) {
                    let dest = dir.join(format!("background.{ext}"));
                    std::fs::copy(source, &dest)?;
                    image_url = file_url(&dest);
                }
            }
            let body = rewrite_image(&json, &image_url)?;
            hm_data::fs::write_file_atomic(
                &dir.join("skin.json"),
                body.as_bytes(),
                hm_data::fs::AtomicWriteOptions::fast(),
            )?;
            index.presets.push(UserSkinPreset {
                id,
                name: clean_name(&name)?,
                created_at: now,
                updated_at: now,
            });
        }
        write_index(user_data, &index)?;
        Ok(index)
    })();
    if result.is_err() {
        if let Some(dir) = created {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
    result
}

pub fn read(user_data: &Path, id: &str) -> SkinResult<UserSkinSelection> {
    let index = load_index(user_data)?;
    let preset = index
        .presets
        .into_iter()
        .find(|p| p.id == id)
        .ok_or(SkinPresetError::NotFound)?;
    let dir = slot(user_data, id)?;
    // B4-13：GBK 编辑器改过的皮肤 json 照样读（有损解码），不再整份读不出
    let json = hm_data::fs::read_text_file_with_retry(&dir.join("skin.json"))?.text;
    clean_json(&json)?;
    let image = slot_image(&dir, Some(&json)).map_or_else(String::new, |p| file_url(&p));
    Ok(UserSkinSelection {
        preset,
        json,
        image,
    })
}

pub fn save(
    user_data: &Path,
    id: Option<&str>,
    name: &str,
    json: &str,
    image: &str,
    now: i64,
) -> SkinResult<UserSkinSelection> {
    let index = load_index(user_data)?;
    let old = id.and_then(|wanted| index.presets.iter().find(|p| p.id == wanted).cloned());
    if id.is_some() && old.is_none() {
        return Err(SkinPresetError::NotFound);
    }
    let id = match old.as_ref() {
        Some(preset) => preset.id.clone(),
        None => unused_id(
            user_data,
            &format!("user-{:x}-{:x}", now.unsigned_abs(), std::process::id()),
            now.unsigned_abs(),
        )?,
    };
    let dir = slot(user_data, &id)?;
    let is_new = old.is_none();
    let json_path = dir.join("skin.json");
    let old_json = std::fs::read(&json_path).ok();
    let old_image = slot_image(
        &dir,
        old_json
            .as_deref()
            .and_then(|b| std::str::from_utf8(b).ok()),
    );
    let source = decode_file_url(image).filter(|p| p.exists());
    let mut copied: Option<PathBuf> = None;
    let result = (|| {
        std::fs::create_dir_all(&dir)?;
        let mut final_image = old_image.clone();
        if let Some(source) = source {
            if old_image.as_ref() != Some(&source) {
                let ext = image_ext(&source).ok_or(SkinPresetError::InvalidImage)?;
                let dest = dir.join(format!("background-{now:x}.{ext}"));
                std::fs::copy(source, &dest)?;
                copied = Some(dest.clone());
                final_image = Some(dest);
            }
        } else if image.is_empty() {
            final_image = None;
        }
        let image_url = final_image
            .as_ref()
            .map_or_else(String::new, |p| file_url(p));
        let body = rewrite_image(&clean_json(json)?, &image_url)?;
        hm_data::fs::write_file_atomic(
            &json_path,
            body.as_bytes(),
            hm_data::fs::AtomicWriteOptions::fast(),
        )?;
        let preset = UserSkinPreset {
            id: id.clone(),
            name: clean_name(name)?,
            created_at: old.as_ref().map_or(now, |p| p.created_at),
            updated_at: now,
        };
        let mut presets = index.presets.clone();
        if let Some(pos) = presets.iter().position(|p| p.id == id) {
            presets[pos] = preset.clone();
        } else {
            presets.push(preset.clone());
        }
        write_index(
            user_data,
            &UserSkinIndex {
                schema_version: INDEX_VERSION,
                presets,
            },
        )?;
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for path in entries.flatten().map(|e| e.path()) {
                if path != json_path && final_image.as_ref() != Some(&path) {
                    let _ = std::fs::remove_file(path);
                }
            }
        }
        Ok(UserSkinSelection {
            preset,
            json: body,
            image: image_url,
        })
    })();
    if result.is_err() {
        if is_new {
            let _ = std::fs::remove_dir_all(&dir);
        } else {
            if let Some(bytes) = old_json {
                // C3-12：回滚写失败要留痕（否则槽里是半新半旧的皮肤，诊断包里查不到）
                if let Err(e) = hm_data::fs::write_file_atomic(
                    &json_path,
                    &bytes,
                    hm_data::fs::AtomicWriteOptions::fast(),
                ) {
                    tracing::warn!("[skin] 保存失败后回滚 skin.json 也失败：{e}");
                }
            }
            if let Some(path) = copied {
                let _ = std::fs::remove_file(path);
            }
        }
    }
    result
}

pub fn rename(user_data: &Path, id: &str, name: &str, now: i64) -> SkinResult<UserSkinPreset> {
    let mut index = load_index(user_data)?;
    let preset = index
        .presets
        .iter_mut()
        .find(|p| p.id == id)
        .ok_or(SkinPresetError::NotFound)?;
    preset.name = clean_name(name)?;
    preset.updated_at = now;
    let out = preset.clone();
    write_index(user_data, &index)?;
    Ok(out)
}

pub fn delete(user_data: &Path, id: &str, now: i64) -> SkinResult<()> {
    let mut index = load_index(user_data)?;
    if !index.presets.iter().any(|p| p.id == id) {
        return Err(SkinPresetError::NotFound);
    }
    let dir = slot(user_data, id)?;
    let tomb = root(user_data).join(format!(".delete-{id}-{now:x}"));
    let moved = dir.exists();
    if moved {
        std::fs::rename(&dir, &tomb)?;
    }
    index.presets.retain(|p| p.id != id);
    if let Err(error) = write_index(user_data, &index) {
        if moved {
            if let Err(e) = std::fs::rename(&tomb, &dir) {
                tracing::warn!("[skin] 删除预设失败后挪回目录也失败（残留 {}）：{e}", tomb.display());
            }
        }
        return Err(error);
    }
    if moved {
        let _ = std::fs::remove_dir_all(tomb);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{delete, ensure_index, file_url, load_index, read, rename, save};

    fn temp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "hm-skins-{name}-{}-{}",
            std::process::id(),
            crate::logging::now_ms()
        ));
        std::fs::create_dir_all(&dir).expect("temp");
        dir
    }

    #[test]
    fn file_url_is_absolute_and_percent_encoded() {
        #[cfg(windows)]
        assert_eq!(
            file_url(std::path::Path::new(r"C:\Skin Images\蓝.png")),
            "file:///C:/Skin%20Images/%E8%93%9D.png"
        );
        #[cfg(not(windows))]
        assert_eq!(
            file_url(std::path::Path::new("/tmp/Skin Images/blue.png")),
            "file:///tmp/Skin%20Images/blue.png"
        );
    }

    #[test]
    fn migrates_legacy_without_removing_current() {
        let user = temp("migration");
        let current = user.join("skins/current");
        std::fs::create_dir_all(&current).expect("current");
        let image = current.join("bg.png");
        std::fs::write(&image, b"png").expect("image");
        let json =
            r#"{"name":"Legacy","surface":{"image":{"src":""}},"overlay":{"image":{"src":""}}}"#;
        let index = ensure_index(&user, "custom:legacy", json, &super::file_url(&image), 10)
            .expect("migrate");
        assert_eq!(index.presets.len(), 1);
        assert!(image.exists(), "旧 current 数据必须保留");
        assert!(user.join("skins/legacy/skin.json").exists());
        let _ = std::fs::remove_dir_all(user);
    }

    #[test]
    fn migration_does_not_overwrite_or_remove_an_unindexed_slot() {
        let user = temp("migration-collision");
        let orphan = user.join("skins/legacy");
        std::fs::create_dir_all(&orphan).expect("orphan slot");
        let marker = orphan.join("keep.txt");
        std::fs::write(&marker, b"keep").expect("marker");

        let index =
            ensure_index(&user, "custom:legacy", r#"{"name":"Copy"}"#, "", 10).expect("migrate");
        assert_eq!(std::fs::read(&marker).expect("marker retained"), b"keep");
        assert_eq!(index.presets.len(), 1);
        assert_ne!(index.presets[0].id, "legacy");
        assert!(user
            .join("skins")
            .join(&index.presets[0].id)
            .join("skin.json")
            .exists());
        let _ = std::fs::remove_dir_all(user);
    }

    #[test]
    fn read_returns_the_image_recorded_in_skin_json() {
        // CR-42：槽里残留多张图（上次保存中途崩溃）时，取 skin.json 记录的那张，而不是目录里第一张
        let user = temp("read-recorded");
        ensure_index(&user, "slate", "{}", "", 1).expect("index");
        let src = user.join("pick.png");
        std::fs::write(&src, b"png").expect("源图");
        let saved = save(
            &user,
            None,
            "One",
            r#"{"surface":{"image":{"src":""}}}"#,
            &file_url(&src),
            2,
        )
        .expect("save");
        let dir = user.join("skins").join(&saved.preset.id);
        for i in 0..8 {
            std::fs::write(dir.join(format!("background-stale{i}.png")), b"old").expect("残留");
        }
        let got = read(&user, &saved.preset.id).expect("read");
        assert_eq!(got.image, saved.image, "必须是 skin.json 里那张");
        // skin.json 指向的图没了：回落目录里的图，而不是空
        let recorded = dir.join("background-2.png");
        std::fs::remove_file(&recorded).expect("删记录的图");
        let fallback = read(&user, &saved.preset.id).expect("read");
        assert!(
            fallback.image.contains("background-stale"),
            "{}",
            fallback.image
        );
        let _ = std::fs::remove_dir_all(user);
    }

    /// B4-13：GBK 编辑器改过的皮肤 json（含非 UTF-8 字节）照样读得出——旧实现
    /// `read_to_string` 整份失败，这个预设就再也选不上。
    #[test]
    fn read_tolerates_non_utf8_skin_json() {
        let user = temp("read-gbk");
        ensure_index(&user, "slate", "{}", "", 1).expect("index");
        let saved = save(&user, None, "One", r#"{"name":"One"}"#, "", 2).expect("save");
        let file = user.join("skins").join(&saved.preset.id).join("skin.json");
        let mut body = br#"{"name":""#.to_vec();
        body.extend_from_slice(&[0xd5, 0xc5]);
        body.extend_from_slice(br#""}"#);
        std::fs::write(&file, &body).expect("写 GBK");
        let got = read(&user, &saved.preset.id).expect("有损读");
        assert!(got.json.contains("name"));
        let _ = std::fs::remove_dir_all(user);
    }

    #[test]
    fn rename_and_delete_keep_index_consistent() {
        let user = temp("crud");
        ensure_index(&user, "slate", "{}", "", 1).expect("index");
        let saved = save(&user, None, "One", r#"{"name":"One"}"#, "", 2).expect("save");
        rename(&user, &saved.preset.id, "Two", 3).expect("rename");
        assert_eq!(load_index(&user).expect("index").presets[0].name, "Two");
        delete(&user, &saved.preset.id, 4).expect("delete");
        assert!(load_index(&user).expect("index").presets.is_empty());
        assert!(!user.join("skins").join(saved.preset.id).exists());
        let _ = std::fs::remove_dir_all(user);
    }

    /// TD-12：枚举化后的 `Display` 与原错误串逐字相同（日志口径不变）。
    #[test]
    fn error_display_matches_legacy_strings() {
        use super::SkinPresetError as E;
        assert_eq!(E::InvalidName.to_string(), "invalid name");
        assert_eq!(E::JsonTooBig.to_string(), "json too big");
        assert_eq!(E::InvalidJson.to_string(), "invalid json");
        assert_eq!(E::InvalidId.to_string(), "invalid id");
        assert_eq!(E::InvalidIndex.to_string(), "invalid index");
        assert_eq!(E::InvalidImage.to_string(), "invalid image");
        assert_eq!(E::NotFound.to_string(), "not found");
        assert_eq!(
            E::IdExhausted.to_string(),
            "could not allocate skin preset id"
        );
        let io = std::io::Error::other("boom");
        assert_eq!(E::from(io).to_string(), "boom");
    }
}
