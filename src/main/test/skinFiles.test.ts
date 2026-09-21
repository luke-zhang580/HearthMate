import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {
  cleanupSkinCurrentExcept,
  deleteUserSkinPreset,
  ensureUserSkinIndex,
  listUserSkinPresets,
  renameUserSkinPreset,
  saveUserSkinPreset,
  skinBgDest,
  skinBgUniqueDest,
  skinCurrentDir,
  skinIndexPath,
  skinPresetFsIo,
  skinSlotJsonPath,
  toFileUrl,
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

function tempUserData(label: string): string {
  return fs.mkdtempSync(path.join(os.tmpdir(), `hm-skin-${label}-`));
}

test('命名预设迁移：复制 custom/current，索引提交后旧数据仍可回退', () => {
  const userData = tempUserData('migration');
  try {
    const current = skinCurrentDir(userData);
    fs.mkdirSync(current, { recursive: true });
    const oldImage = path.join(current, 'bg.png');
    fs.writeFileSync(oldImage, 'old-image');
    const index = ensureUserSkinIndex(
      userData,
      {
        preset: 'custom:legacy-blue',
        json: JSON.stringify({
          name: '旧蓝色',
          surface: { image: { src: toFileUrl(oldImage) } },
          overlay: { image: { src: toFileUrl(oldImage) } },
        }),
        image: toFileUrl(oldImage),
      },
      skinPresetFsIo,
      100,
    );
    assert.deepEqual(
      index.presets.map((p) => p.id),
      ['legacy-blue'],
    );
    assert.equal(fs.readFileSync(oldImage, 'utf8'), 'old-image', '迁移不得删除/改写 current');
    const migrated = fs.readFileSync(skinSlotJsonPath(userData, 'legacy-blue'), 'utf8');
    assert.match(migrated, /skins[\\/]+legacy-blue/);
  } finally {
    fs.rmSync(userData, { recursive: true, force: true });
  }
});

test('命名预设迁移：索引缺失但同名槽已存在时不得覆盖或回滚删除', () => {
  const userData = tempUserData('migration-collision');
  try {
    const orphanSlot = path.dirname(skinSlotJsonPath(userData, 'legacy-blue'));
    fs.mkdirSync(orphanSlot, { recursive: true });
    const marker = path.join(orphanSlot, 'keep.txt');
    fs.writeFileSync(marker, 'keep');

    const index = ensureUserSkinIndex(
      userData,
      { preset: 'custom:legacy-blue', json: '{"name":"迁移副本"}', image: '' },
      skinPresetFsIo,
      100,
    );

    assert.equal(fs.readFileSync(marker, 'utf8'), 'keep');
    assert.equal(index.presets.length, 1);
    assert.notEqual(index.presets[0]?.id, 'legacy-blue');
    assert.equal(fs.existsSync(skinSlotJsonPath(userData, index.presets[0]!.id)), true);
  } finally {
    fs.rmSync(userData, { recursive: true, force: true });
  }
});

test('命名预设重命名只改索引；删除同时移除槽与索引项', () => {
  const userData = tempUserData('crud');
  try {
    ensureUserSkinIndex(userData);
    const saved = saveUserSkinPreset(
      userData,
      { name: '一号', json: '{"name":"one"}' },
      skinPresetFsIo,
      1,
    );
    const renamed = renameUserSkinPreset(userData, saved.preset.id, '二号', skinPresetFsIo, 2);
    assert.equal(renamed.name, '二号');
    assert.equal(listUserSkinPresets(userData).presets[0]?.name, '二号');
    deleteUserSkinPreset(userData, saved.preset.id);
    assert.deepEqual(listUserSkinPresets(userData).presets, []);
    assert.equal(fs.existsSync(path.dirname(skinSlotJsonPath(userData, saved.preset.id))), false);
  } finally {
    fs.rmSync(userData, { recursive: true, force: true });
  }
});

test('命名预设保存失败回滚：索引写失败不留下新槽，也不覆盖旧 JSON', () => {
  const userData = tempUserData('rollback');
  try {
    ensureUserSkinIndex(userData);
    const saved = saveUserSkinPreset(
      userData,
      { name: '原值', json: '{"name":"before"}' },
      skinPresetFsIo,
      1,
    );
    const oldJson = fs.readFileSync(skinSlotJsonPath(userData, saved.preset.id), 'utf8');
    const failing = {
      ...skinPresetFsIo,
      writeAtomic(p: string, data: string | Buffer): void {
        if (path.resolve(p) === path.resolve(skinIndexPath(userData)))
          throw new Error('index fail');
        skinPresetFsIo.writeAtomic(p, data);
      },
    };
    assert.throws(
      () =>
        saveUserSkinPreset(
          userData,
          { id: saved.preset.id, name: '覆盖', json: '{"name":"after"}' },
          failing,
          2,
        ),
      /index fail/,
    );
    assert.equal(fs.readFileSync(skinSlotJsonPath(userData, saved.preset.id), 'utf8'), oldJson);
    assert.equal(listUserSkinPresets(userData).presets[0]?.name, '原值');
  } finally {
    fs.rmSync(userData, { recursive: true, force: true });
  }
});
