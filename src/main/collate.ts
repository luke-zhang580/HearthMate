/**
 * 卡名统一定序器。
 *
 * `String.prototype.localeCompare` 不带 locale 参数时跟随运行机器的系统语言：
 * 同一份中文卡名在 zh 环境按拼音、在 en/C 环境按码点排序，UI 顺序与测试断言
 * 都会随部署机器漂移。这里固定用 zh 定序（Han 按拼音，拉丁字母仍是字母序，
 * 对英文卡名无感知差异），与 trackerBg bgTriplesNear 既有的 'zh' 口径一致。
 */
// 数组形式自带回退：个别 ICU 数据不全的运行环境解析不了完整 tag 时退到 'zh'。
const collator = new Intl.Collator(['zh-Hans-CN', 'zh']);

export function compareCardName(a: string, b: string): number {
  return collator.compare(a, b);
}
