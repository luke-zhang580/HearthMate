//! `scripts/lib/bundleGuard.mjs` 的移植（r14-xtask-port）：「禁止进包」清单（IR2-H-16）——随包资源映射与前端产物里
//! 不得混进测试夹具、测试文件、测试目录、sourcemap、对拍向量。体积闸只看总量，`fixtures/` 误进 resources 时安装包
//! 仍在上限以内，所以另按路径形状拦。`stage-tauri` 用（以后 verify-bundle 也用）。

use regex::Regex;

/// 每条：（正则源码, 是否带 JS 的 `i` 标志, 原因）。正则源码与 JS 版逐字相同（只是 `\/` 写成 `/`）；`i` 标志编成
/// `(?i-u:…)`——ASCII 大小写折叠，与 JS 非 Unicode 模式的 `i` 对 ASCII 模式同口径（不让 `s` 匹配 U+017F）。
const FORBIDDEN_BUNDLE_RULES: [(&str, bool, &str); 5] = [
    (r"(^|/)fixtures(/|$)", false, "测试夹具（fixtures/）"),
    (r"(^|/)src/test(/|$)", false, "测试目录（src/test）"),
    (r"\.test\.[cm]?[jt]sx?$", true, "测试文件（*.test.*）"),
    (r"\.map$", true, "sourcemap（*.map）"),
    (
        r"(^|/)contract/vectors\.[cm]?[jt]s$",
        false,
        "对拍向量（contract/vectors，仅测试用）",
    ),
];

fn compiled_rules() -> Vec<(Regex, &'static str)> {
    FORBIDDEN_BUNDLE_RULES
        .iter()
        .map(|(src, ci, why)| {
            let pattern = if *ci {
                format!("(?i-u:{src})")
            } else {
                (*src).to_string()
            };
            let re = Regex::new(&pattern)
                .unwrap_or_else(|err| panic!("xtask 内置正则无效 {pattern}：{err}"));
            (re, *why)
        })
        .collect()
}

/// 挑出命中禁止规则的路径（`\` 先规范成 `/`），逐条附原因：`路径（原因）`。
pub fn forbidden_bundle_paths<S: AsRef<str>>(paths: &[S]) -> Vec<String> {
    let rules = compiled_rules();
    paths
        .iter()
        .filter_map(|raw| {
            let p = raw.as_ref().replace('\\', "/");
            rules
                .iter()
                .find(|(re, _)| re.is_match(&p))
                .map(|(_, why)| format!("{p}（{why}）"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::js_consts;

    /// 同 src/test/installerHardening.test.ts「IR2-H-16」的样本。
    #[test]
    fn forbidden_paths_match_js_vectors() {
        let got = forbidden_bundle_paths(&[
            "data/rules/secrets.json",
            "locales/zh-CN.json",
            "renderer/js/app.js",
            "fixtures/golden/power/real-bg-1.log",
            "crates/hm-app/../../fixtures/x",
            "src/test/rendererDeckLib.test.ts",
            "renderer\\js\\app.js.map",
            "renderer/js/foo.test.js",
            "shared/contract/vectors.js",
            "shared/contract/types.js",
            "a/B.TEST.MJS",
            "a/x.MAP",
            "a/x.\u{17F}ap",
        ]);
        assert_eq!(
            got,
            [
                "fixtures/golden/power/real-bg-1.log（测试夹具（fixtures/））",
                "crates/hm-app/../../fixtures/x（测试夹具（fixtures/））",
                "src/test/rendererDeckLib.test.ts（测试目录（src/test））",
                "renderer/js/app.js.map（sourcemap（*.map））",
                "renderer/js/foo.test.js（测试文件（*.test.*））",
                "shared/contract/vectors.js（对拍向量（contract/vectors，仅测试用））",
                "a/B.TEST.MJS（测试文件（*.test.*））",
                "a/x.MAP（sourcemap（*.map））",
            ]
        );
    }

    /// 规则与 `scripts/lib/bundleGuard.mjs` 逐条同源（同 r13-xtask ③）。
    #[test]
    fn rules_match_js() {
        let js = js_consts::script("lib/bundleGuard.mjs");
        let objects = js_consts::object_list(&js, "FORBIDDEN_BUNDLE_RULES");
        let re = Regex::new(r"re:\s*/(.*?)/([a-z]*),").unwrap();
        let got: Vec<(String, bool, String)> = objects
            .iter()
            .map(|o| {
                let c = re.captures(o).unwrap_or_else(|| panic!("{o}"));
                (
                    c[1].replace(r"\/", "/"),
                    &c[2] == "i",
                    js_consts::field_string(o, "why").unwrap(),
                )
            })
            .collect();
        let want: Vec<(String, bool, String)> = FORBIDDEN_BUNDLE_RULES
            .iter()
            .map(|(src, ci, why)| ((*src).to_string(), *ci, (*why).to_string()))
            .collect();
        assert_eq!(got, want);
    }
}
