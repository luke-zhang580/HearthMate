//! 从已保存的官网分页响应生成随包衍生关系；解析、分页与校验复用生产加载器。
//! `--pages <dir>` 中放 `page-1.json` 到 `page-N.json`，N 取第一页的 pageCount。

use std::fs;
use std::io::Read as _;
use std::path::PathBuf;
use std::process::ExitCode;

use hm_data::cards::related::fetch_related_from_blizzard;
use hm_data::net::http_client::{HttpClient, HttpError, HttpRequest, HttpResponse};
use hm_data::net::sources::DEFAULT_OFFICIAL_CARDS_API_BASE;

use crate::jscompat::node;

#[derive(Debug)]
struct SavedPages(PathBuf);

impl HttpClient for SavedPages {
    fn fetch_response_limited_with_progress(
        &self,
        req: &HttpRequest,
        _progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<HttpResponse, HttpError> {
        let page = req
            .url
            .rsplit_once("&page=")
            .and_then(|(_, p)| p.parse::<u32>().ok())
            .ok_or_else(|| HttpError::Network("missing page number".into()))?;
        let path = self.0.join(format!("page-{page}.json"));
        let mut bytes = Vec::new();
        fs::File::open(&path)
            .and_then(|file| file.take(req.max_bytes + 1).read_to_end(&mut bytes))
            .map_err(|e| HttpError::Network(format!("{}: {e}", path.display())))?;
        if bytes.len() as u64 > req.max_bytes {
            return Err(HttpError::TooLarge {
                actual: bytes.len() as u64,
                limit: req.max_bytes,
            });
        }
        // PowerShell 保存的 UTF-8 响应可能带 BOM。
        Ok(HttpResponse::ok(
            bytes
                .strip_prefix(&[0xef, 0xbb, 0xbf])
                .unwrap_or(&bytes)
                .to_vec(),
        ))
    }
}

pub fn run(args: &[String]) -> crate::Result<ExitCode> {
    let Some(pages) = node::arg(args, "--pages") else {
        eprintln!("用法：cargo xtask-gen build-related-snapshot --pages <dir> [--out <file.json>]");
        return Ok(ExitCode::from(2));
    };
    let data = fetch_related_from_blizzard(
        &SavedPages(pages.into()),
        DEFAULT_OFFICIAL_CARDS_API_BASE,
        |page, total| {
            println!("related: {page}/{total}");
        },
    )?;
    let out = node::arg(args, "--out").map_or_else(
        || node::repo_root().map(|p| p.join("data/related-cards.json")),
        |p| Ok(PathBuf::from(p)),
    )?;
    let mut bytes = serde_json::to_vec(&data)?;
    bytes.push(b'\n');
    fs::write(&out, bytes)?;
    println!(
        "已写入 {}：{} 个母卡组，{} 个反向关系",
        out.display(),
        data.children.len(),
        data.parents.len()
    );
    Ok(ExitCode::SUCCESS)
}
