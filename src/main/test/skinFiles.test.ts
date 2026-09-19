import test from 'node:test';
import assert from 'node:assert/strict';
import * as path from 'node:path';
import {
  cleanupSkinCurrentExcept,
  skinBgDest,
  skinBgUniqueDest,
  skinCurrentDir,
} from '../skinFiles';

test('A03：skinBgUniqueDest 与固定 dest 分离，token 只保留安全字符', () => {
  const userData = path.join('U', 'data');
  const unique = skinBgUniqueDest(userData, '.png', '../ab!!cd');
  assert.equal(unique, path.join(skinCurrentDir(userData), 'bg-abcd.png'));
  assert.notEqual(unique, skinBgDest(userData, '.png'));
  assert.equal(
    skinBgUniqueDest(userData, '.jpg', '***'),
    path.join(skinCurrentDir(userData), 'bg-new.jpg'),
  );
});

test('A03：cleanupSkinCurrentExcept 保留 keep，删除其余', () => {
  const dir = path.join('U', 'skins', 'current');
  const keep = path.join(dir, 'bg-new.png');
  const removed: string[] = [];
  cleanupSkinCurrentExcept(dir, keep, {
    readdir: () => ['bg-old.png', 'bg-new.png', 'bg.jpg'],
    rm: (p) => removed.push(p),
  });
  assert.deepEqual(removed.sort(), [path.join(dir, 'bg-old.png'), path.join(dir, 'bg.jpg')].sort());
});
