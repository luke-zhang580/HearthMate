/** 卡牌 id 归一：剥去 CORE_/VAN_ 集合前缀（主进程 poolRules/archetypes/secrets 与渲染层共用的唯一实现）。 */
export function stripSetPrefix(cardId: string): string {
  return cardId.replace(/^(CORE_|VAN_)/i, '');
}
