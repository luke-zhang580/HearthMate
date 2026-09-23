/**
 * 卡牌 id 归一（D-17）：渲染层的唯一实现，不得在别处再写 `replace(/^(CORE_|VAN_)/i, '')` 或自造多键查找。
 * 口径源是 Rust `hm_core::card_id`（宿主侧卡库 / 云统计 / 原型都用它）；这里的复刻与 Rust 由生成的
 * 对拍向量逐条锁住（C1-11，src/test/contractVectors.test.ts）。
 */

/** 剥去 CORE_/VAN_ 集合前缀（大小写不敏感）。 */
export function stripSetPrefix(cardId: string): string {
  return cardId.replace(/^(CORE_|VAN_)/i, '');
}

/**
 * 开局幸运币（后手判定）。经典 id 是 GAME_005；各资料片有皮肤变体
 * （REV_COIN2 / TLC_COIN1 / JAIL_EVENT_COIN…）。不认附魔 GAME_005e、剧情多枚币。
 */
export function isTheCoin(cardId: string): boolean {
  if (!cardId) return false;
  const id = stripSetPrefix(cardId);
  if (id === 'GAME_005') return true;
  return /^(?:[A-Z][A-Z0-9]*_)(?:EVENT_)?COIN\d*$/i.test(id);
}

/**
 * CORE_/VAN_ 复刻与基础 id 互查键：[原 id, 剥前缀 id, CORE_+剥前缀, VAN_+剥前缀]，去重保序。
 * 查表两端都用它建键/取键即可对上（解包键、云端表键与对局 id 前缀写法不一致）。
 */
export function cardIdLookupKeys(cardId: string): string[] {
  if (!cardId) return [];
  const stripped = stripSetPrefix(cardId);
  const keys = [cardId];
  if (stripped !== cardId) keys.push(stripped);
  for (const prefix of ['CORE_', 'VAN_'] as const) {
    const alt = `${prefix}${stripped}`;
    if (!keys.includes(alt)) keys.push(alt);
  }
  return keys;
}
