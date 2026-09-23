// 本文件由 ts-rs 从 Rust 契约类型生成（D-1），不要手改。
// 重新生成：HM_TS_BLESS=1 cargo test -p hm-app --test ts_contract（生成物与提交内容不一致时该测试失败）。
// IPC 返回形状（宿主自己拼的那些；返回裸契约类型的命令直接用上面各模块的类型）

import type { MatchRecord } from './records.js';

export type IpcResult = { ok: boolean, error: string | null, };

export type IpcApplied = { ok: boolean, error: string | null, applyErrors?: Array<string>, };

export type IpcSavedPath = { ok: boolean, path?: string, error?: string, };

export type IpcOpenResult = { ok: boolean, error?: string, };

export type MatchPageRow = MatchRecord & { recordKey?: string };

export type MatchPageReply = { 
/**
 * 当前范围内命中筛选的总条数
 */
total: number, records: Array<MatchPageRow>, 
/**
 * 归档局数；**只在不含归档时出现**——「加载更早」据此判断后面还有没有东西可翻
 */
archived?: number, };

export type SearchCardRow = { cardId: string, name: string, cost: number, 
/**
 * 宿主每行都给；渲染层旧声明是可选，保持可选
 */
dbfId?: number, rarity?: string, cardClass?: string, type?: string, };

export type SearchCardsReply = { cards: Array<SearchCardRow>, 
/**
 * 宿主按上限截断了结果（还有更多匹配）
 */
truncated: boolean, };

export type HeroDbfReply = { ok: boolean, error: string | null, dbfId?: number, };
