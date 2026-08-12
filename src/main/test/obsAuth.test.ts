import test from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { obsAuthString } from '../obs';

/** 用 node:crypto 独立计算期望值（与实现对照） */
function expectedAuth(password: string, salt: string, challenge: string): string {
  const secret = createHash('sha256').update(password + salt, 'utf8').digest('base64');
  return createHash('sha256').update(secret + challenge, 'utf8').digest('base64');
}

test('obsAuthString: 简单向量（写死期望值）', () => {
  // password=test, salt=salt, challenge=challenge — 由 node:crypto 预计算
  assert.equal(obsAuthString('test', 'salt', 'challenge'), 'e8+6Scly80/OsQGEYK6+RY6JrukPbvA3qve+QIjpdno=');
  assert.equal(obsAuthString('test', 'salt', 'challenge'), expectedAuth('test', 'salt', 'challenge'));
});

test('obsAuthString: 协议文档示例盐/挑战（写死期望值）', () => {
  const password = 'supersecretpassword';
  const salt = 'lM1GncleQOaCu9lT1yeUZhFYnqhsLLP1G5lAGo3ixaI=';
  const challenge = '+IxH4CnCiqpX1rM9scsNynZzbOe4KhDeYcTNS3PDaeY=';
  assert.equal(obsAuthString(password, salt, challenge), '1Ct943GAT+6YQUUX47Ia/ncufilbe6+oD6lY+5kaCu4=');
  assert.equal(obsAuthString(password, salt, challenge), expectedAuth(password, salt, challenge));
});

test('obsAuthString: 空密码仍按规范哈希（写死期望值）', () => {
  // password='', salt=s, challenge=c — 由 node:crypto 预计算
  assert.equal(obsAuthString('', 's', 'c'), 'kmEaZ9AUg7cRF07bRxvHT8JbwCU8B7877A/FP6woVNY=');
  assert.equal(obsAuthString('', 's', 'c'), expectedAuth('', 's', 'c'));
});
