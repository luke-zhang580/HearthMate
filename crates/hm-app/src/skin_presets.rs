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
/// 底图体积上限（TS `SKIN_IMAGE_MAX_BYTES`）：「选底图」与「存预设」同一口径（E1-08）。
pub const SKIN_IMAGE_MAX_BYTES: u64 = 8 * 1024 * 1024;

/// 预设索引条目：定义在契约里（`hm_contract::ipc::UserSkinPreset`，`skin-preset-*` 回包直接带它；
/// WASM 批 0 ① w0-typed-b 移入），这里保留旧路径。serde 口径未变，盘上 `index.json` 照旧读写。
pub use hm_core::ipc::UserSkinPreset;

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

/// `has_windows_drive_prefix` / `decode_file_url` 已下沉 `hm_domain::text`（WP-2C W2 / P2-1）。
pub use hm_domain::text::{decode_file_url, has_windows_drive_prefix};

/// 路径逐段落在 `root` 之下（不碰文件系统；Windows 上不分大小写）。
fn lexically_under(path: &Path, root: &Path) -> bool {
    let same = |a: std::path::Component<'_>, b: std::path::Component<'_>| {
        if cfg!(windows) {
            a.as_os_str()
                .to_string_lossy()
                .eq_ignore_ascii_case(&b.as_os_str().to_string_lossy())
        } else {
            a == b
        }
    };
    let mut rest = path.components();
    for rc in root.components() {
        match rest.next() {
            Some(pc) if same(pc, rc) => {}
            _ => return false,
        }
    }
    rest.next().is_some()
}

/// 渲染层给的底图 URL → 可以复制进预设槽的来源（E1-08）。
///
/// 旧实现把**任意** `file://` 路径复制进 asset 协议的放行根（`<userData>/skins`），绕过 EN-02 的
/// scope 收口，也不查体积。现在只收 `skins/current/`（「选底图」复制进来的）或某个预设槽目录里的
/// 图片：先按形状（[`decode_file_url`]）与字面前缀筛，过关的才 canonicalize 再比一次前缀
/// （防符号链接跳出去），最后按 [`SKIN_IMAGE_MAX_BYTES`] 查体积。
///
/// `Ok(None)`：空串、非 `file:` 值（内置 `asset:` 底图）或文件已不存在——沿用旧行为，由调用方
/// 决定清空还是保留原图。
fn preset_image_source(user_data: &Path, image: &str) -> SkinResult<Option<PathBuf>> {
    if !image.starts_with("file:") {
        return Ok(None);
    }
    let path = decode_file_url(image).ok_or(SkinPresetError::InvalidImage)?;
    let skins = root(user_data);
    if !lexically_under(&path, &skins) {
        return Err(SkinPresetError::InvalidImage);
    }
    let canon = match path.canonicalize() {
        Ok(p) => p,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let skins = skins.canonicalize()?;
    let dir = canon.parent().ok_or(SkinPresetError::InvalidImage)?;
    let in_slot = dir.parent() == Some(skins.as_path())
        && dir
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(valid_id);
    if !in_slot {
        return Err(SkinPresetError::InvalidImage);
    }
    let meta = std::fs::metadata(&canon)?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > SKIN_IMAGE_MAX_BYTES {
        return Err(SkinPresetError::InvalidImage);
    }
    Ok(Some(canon))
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
        || old_image
            .as_ref()
            .is_some_and(|p| lexically_under(p, &current));
    // 迁移只复制 skins 树里的图（E1-08 同一道关）；设置里指到别处的旧值不复制、也不让迁移失败
    let old_image = preset_image_source(user_data, legacy_image).ok().flatten();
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
            if let Some(source) = old_image {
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
    // E1-08：来源只收 skins/current 或预设槽里的图，形状 / 前缀 / 体积不对直接拒（此时还没建槽）
    let source = preset_image_source(user_data, image)?;
    let old_canonical = old_image.as_ref().and_then(|p| p.canonicalize().ok());
    let mut copied: Option<PathBuf> = None;
    let result = (|| {
        std::fs::create_dir_all(&dir)?;
        let mut final_image = old_image.clone();
        if let Some(source) = source {
            if old_canonical.as_ref() != Some(&source) {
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
                tracing::warn!(
                    "[skin] 删除预设失败后挪回目录也失败（残留 {}）：{e}",
                    tomb.display()
                );
            }
        }
        return Err(error);
    }
    if moved {
        if let Err(e) = std::fs::remove_dir_all(&tomb) {
            // 索引已提交：预设已删，只是目录还在，留给下次启动的 `sweep_deleted`
            tracing::warn!(
                "[skin] 删除预设后清理目录失败（残留 {}，下次启动再清）：{e}",
                tomb.display()
            );
        }
    }
    Ok(())
}

/// 清扫 [`delete`] 没删掉的 `.delete-*` 目录，返回清掉了几个。
///
/// 启动时在阻塞线程里调一次。调用方须持设置串行闸（`AppContext::settings_serial`）：与 `skin-preset-delete`
/// 互斥，不会扫到正在删、写索引失败时还要挪回去的那一份。
///
/// 索引仍列着的预设说明那次删除没有提交（改名之后、写索引之前退出）：目录挪回原位，不当残留删。
/// 索引在但读不出时分不清哪些删除已提交，整轮不清扫。
pub fn sweep_deleted(user_data: &Path) -> usize {
    let entries = match std::fs::read_dir(root(user_data)) {
        Ok(entries) => entries,
        Err(e) if hm_data::fs::is_not_found_error(&e) => return 0,
        Err(e) => {
            tracing::warn!("[skin] 清扫删预设残留时列不出 skins 目录：{e}");
            return 0;
        }
    };
    let listed: Vec<String> = if index_path(user_data).exists() {
        match load_index(user_data) {
            Ok(index) => index.presets.into_iter().map(|p| p.id).collect(),
            Err(e) => {
                tracing::warn!("[skin] 读不出预设索引，本次不清扫删预设残留：{e}");
                return 0;
            }
        }
    } else {
        Vec::new()
    };
    let mut swept = 0;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(rest) = name.to_str().and_then(|n| n.strip_prefix(".delete-")) else {
            continue;
        };
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        // 墓碑名是 `.delete-{id}-{时刻 hex}`，id 本身可以含 `-`
        let id = rest.rsplit_once('-').map_or(rest, |(id, _)| id);
        if listed.iter().any(|listed| listed == id) {
            restore_uncommitted_delete(user_data, id, &entry.path());
            continue;
        }
        match std::fs::remove_dir_all(entry.path()) {
            Ok(()) => swept += 1,
            Err(e) => tracing::warn!(
                "[skin] 清扫删预设残留目录失败（{}）：{e}",
                entry.path().display()
            ),
        }
    }
    swept
}

fn restore_uncommitted_delete(user_data: &Path, id: &str, tomb: &Path) {
    match slot(user_data, id) {
        Ok(dir) if !dir.exists() => match std::fs::rename(tomb, &dir) {
            Ok(()) => {
                tracing::warn!("[skin] 预设 {id} 的删除没有提交（索引仍列着它），目录已挪回");
            }
            Err(e) => tracing::warn!(
                "[skin] 预设 {id} 的删除没有提交，挪回目录失败（残留 {}）：{e}",
                tomb.display()
            ),
        },
        _ => tracing::warn!(
            "[skin] 索引仍列着预设 {id}，残留目录 {} 保留不删",
            tomb.display()
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::{delete, ensure_index, file_url, load_index, read, rename, save, sweep_deleted};

    /// TD-E-09：启动清扫只删 `.delete-*` 目录，预设槽与同名前缀的普通文件不动；没有 skins 目录时什么也不做。
    #[test]
    fn sweep_removes_only_leftover_delete_dirs() {
        let user = tempfile::tempdir().expect("临时目录");
        assert_eq!(sweep_deleted(user.path()), 0, "还没有 skins 目录");
        let skins = user.path().join("skins");
        let tomb = skins.join(".delete-mine-18f");
        std::fs::create_dir_all(&tomb).expect("残留目录");
        std::fs::write(tomb.join("skin.json"), "{}").expect("残留文件");
        std::fs::create_dir_all(skins.join("mine")).expect("预设槽");
        std::fs::write(skins.join(".delete-note"), "x").expect("同前缀的普通文件");
        assert_eq!(sweep_deleted(user.path()), 1);
        assert!(!tomb.exists());
        assert!(skins.join("mine").is_dir());
        assert!(skins.join(".delete-note").is_file());
    }

    /// 改名到 `.delete-*` 之后、写索引之前退出：索引仍列着这个预设，清扫把目录挪回，不当残留删。
    #[test]
    fn sweep_restores_a_delete_the_index_never_committed() {
        let user = temp("sweep-uncommitted");
        ensure_index(&user, "slate", "{}", "", 1).expect("index");
        let saved = save(&user, None, "One", r#"{"name":"One"}"#, "", 2).expect("save");
        let dir = user.join("skins").join(&saved.preset.id);
        let tomb = user
            .join("skins")
            .join(format!(".delete-{}-{:x}", saved.preset.id, 3));
        std::fs::rename(&dir, &tomb).expect("模拟删到一半");
        assert_eq!(sweep_deleted(&user), 0);
        assert!(dir.join("skin.json").is_file(), "目录挪回原位");
        assert!(!tomb.exists());
        let _ = std::fs::remove_dir_all(user);
    }

    /// 索引读不出时分不清哪些删除已提交：整轮不清扫。
    #[test]
    fn sweep_leaves_everything_when_the_index_is_unreadable() {
        let user = temp("sweep-bad-index");
        let tomb = user.join("skins").join(".delete-mine-18f");
        std::fs::create_dir_all(&tomb).expect("残留目录");
        std::fs::write(user.join("skins").join("index.json"), "{").expect("坏索引");
        assert_eq!(sweep_deleted(&user), 0);
        assert!(tomb.is_dir());
        let _ = std::fs::remove_dir_all(user);
    }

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
        // 来源须在 skins/current 或预设槽里（E1-08）：与「选底图」先复制进 current 的真实流程一致
        std::fs::create_dir_all(user.join("skins/current")).expect("current");
        let src = user.join("skins/current/pick.png");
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

    fn url(path: &std::path::Path) -> String {
        file_url(path)
    }

    /// E1-08：来源不在 skins/current 或预设槽里的图一律拒绝（旧实现把任意位置的图复制进
    /// asset 协议放行根，绕过 EN-02 的 scope 收口），且不留下半成品槽。
    #[test]
    fn save_rejects_images_outside_the_skins_tree() {
        let user = temp("outside");
        ensure_index(&user, "slate", "{}", "", 1).expect("index");
        let outside = user.join("Pictures");
        std::fs::create_dir_all(&outside).expect("dir");
        let src = outside.join("a.png");
        std::fs::write(&src, b"png").expect("源图");
        let err = save(&user, None, "One", "{}", &url(&src), 2).expect_err("必须拒绝");
        assert!(matches!(err, super::SkinPresetError::InvalidImage), "{err}");
        assert!(load_index(&user).expect("index").presets.is_empty());
        // 槽外的 skins 根目录文件（index.json 同级）也不行
        let root_img = user.join("skins/loose.png");
        std::fs::write(&root_img, b"png").expect("源图");
        assert!(save(&user, None, "One", "{}", &url(&root_img), 3).is_err());
        let _ = std::fs::remove_dir_all(user);
    }

    /// E1-08：UNC / 设备路径 / 相对路径 / `..` 在碰文件系统之前就拒（`exists()` 会对 UNC 发起 SMB，
    /// 外泄 NTLM 哈希）。
    #[test]
    fn save_rejects_unc_relative_and_traversal_forms() {
        let user = temp("unc");
        ensure_index(&user, "slate", "{}", "", 1).expect("index");
        for bad in [
            "file:////attacker/share/x.png".to_string(),
            "file://attacker/share/x.png".to_string(),
            "file:///%2F%2Fattacker/share/x.png".to_string(),
            "file:///%5C%5C%3F%5CC:/x.png".to_string(),
            format!("{}/../../x.png", url(&user.join("skins/current"))),
        ] {
            assert!(
                save(&user, None, "One", "{}", &bad, 2).is_err(),
                "应拒绝：{bad}"
            );
        }
        let _ = std::fs::remove_dir_all(user);
    }

    /// E1-08：复制前按 8 MB 上限校验（与 skin-pick-image 同口径），几 GB 的图不再能写满磁盘。
    #[test]
    fn save_rejects_oversized_images() {
        let user = temp("big");
        ensure_index(&user, "slate", "{}", "", 1).expect("index");
        std::fs::create_dir_all(user.join("skins/current")).expect("current");
        let src = user.join("skins/current/huge.png");
        let f = std::fs::File::create(&src).expect("源图");
        f.set_len(super::SKIN_IMAGE_MAX_BYTES + 1).expect("撑大");
        assert!(save(&user, None, "One", "{}", &url(&src), 2).is_err());
        // 恰好 8 MB 可以
        f.set_len(super::SKIN_IMAGE_MAX_BYTES).expect("收回");
        let ok = save(&user, None, "One", "{}", &url(&src), 3).expect("8 MB 以内");
        assert!(ok.image.contains("background-3.png"), "{}", ok.image);
        let _ = std::fs::remove_dir_all(user);
    }

    /// E1-08：兼容面——内置 `asset:` 底图、已不存在的文件都按旧行为处理（保留槽里原图，不报错）；
    /// 另一个预设槽里的图可以拿来存（切预设后再另存）。
    #[test]
    fn save_keeps_legacy_behavior_for_assets_missing_files_and_slot_images() {
        let user = temp("compat");
        ensure_index(&user, "slate", "{}", "", 1).expect("index");
        std::fs::create_dir_all(user.join("skins/current")).expect("current");
        let pick = user.join("skins/current/pick.png");
        std::fs::write(&pick, b"png").expect("源图");
        let first = save(&user, None, "One", "{}", &url(&pick), 2).expect("save");
        assert!(first.image.contains("background-2.png"));
        let id = first.preset.id.clone();
        let again = save(&user, Some(&id), "One", "{}", "asset:wood.png", 3).expect("asset");
        assert_eq!(again.image, first.image, "asset: 不复制，保留原图");
        let gone = url(&user.join("skins/current/gone.png"));
        let kept = save(&user, Some(&id), "One", "{}", &gone, 4).expect("missing");
        assert_eq!(kept.image, first.image, "文件已不存在：保留原图");
        // 同一张图原样回传（选中预设后再保存）：不重复复制
        let same = save(&user, Some(&id), "One", "{}", &first.image, 5).expect("same");
        assert_eq!(same.image, first.image);
        // 另一个槽的图 → 复制进新槽
        let other = save(&user, None, "Two", "{}", &first.image, 6).expect("slot image");
        assert_ne!(other.preset.id, id);
        assert!(other.image.contains(&other.preset.id), "{}", other.image);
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
