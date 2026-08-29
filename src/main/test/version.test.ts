import test from 'node:test';
import assert from 'node:assert/strict';
import {
  githubReleaseTagName,
  githubReleasesFetchHeaders,
  githubReleasesLatestUrl,
  githubReleaseFetchOk,
  githubReleaseShouldNotify,
  isNewerVersion,
  newerReleaseTag,
  readPackageVersion,
  UPDATE_CHECK_DELAY_MS,
  updateCheckAllowed,
  updateSourceConfigured,
} from '../version';

test('isNewerVersion：核心版本数字比较', () => {
  assert.equal(isNewerVersion('1.2.4', '1.2.3'), true);
  assert.equal(isNewerVersion('1.3.0', '1.2.9'), true);
  assert.equal(isNewerVersion('2.0.0', '1.9.9'), true);
  assert.equal(isNewerVersion('1.2.3', '1.2.3'), false);
  assert.equal(isNewerVersion('1.2.3', '1.2.4'), false);
  assert.equal(isNewerVersion('1.2.3', '2.0.0'), false);
});

test('isNewerVersion：允许 v 前缀；非法串不报更新', () => {
  assert.equal(isNewerVersion('v1.2.4', 'v1.2.3'), true);
  assert.equal(isNewerVersion('v1.2.4', '1.2.3'), true);
  assert.equal(isNewerVersion('1.2.4', 'v1.2.3'), true);
  assert.equal(isNewerVersion('latest', '1.0.0'), false);
  assert.equal(isNewerVersion('1.0.0', ''), false);
  assert.equal(isNewerVersion('1.0', '1.0.0'), false);
  assert.equal(isNewerVersion(' 1.0.1 ', '1.0.0'), true);
});

test('isNewerVersion：同核心时稳定版高于预发行', () => {
  assert.equal(isNewerVersion('1.0.0', '1.0.0-beta'), true);
  assert.equal(isNewerVersion('1.0.0-beta', '1.0.0'), false);
  assert.equal(isNewerVersion('1.0.0-beta.2', '1.0.0-beta.1'), true);
  assert.equal(isNewerVersion('1.0.0-beta.1', '1.0.0-beta.2'), false);
  assert.equal(isNewerVersion('1.0.0-beta', '1.0.0-beta'), false);
});

test('readPackageVersion：合法 version；缺省与坏 JSON 回退 0.0.0', () => {
  assert.equal(readPackageVersion('{"version":"0.9.0"}'), '0.9.0');
  assert.equal(readPackageVersion('{"version":" 1.2.3 "}'), '1.2.3');
  assert.equal(readPackageVersion('{"version":""}'), '0.0.0');
  assert.equal(readPackageVersion('{"version":12}'), '0.0.0');
  assert.equal(readPackageVersion('{'), '0.0.0');
  assert.equal(readPackageVersion('{}'), '0.0.0');
});

test('newerReleaseTag：GitHub tag 新于本地才返回 v 前缀版本', () => {
  assert.equal(newerReleaseTag('v1.0.0', '0.9.0'), 'v1.0.0');
  assert.equal(newerReleaseTag('1.2.3', '1.2.3'), undefined);
  assert.equal(newerReleaseTag('v0.8.0', '0.9.0'), undefined);
  assert.equal(newerReleaseTag('', '0.9.0'), undefined);
  assert.equal(newerReleaseTag(12, '0.9.0'), undefined);
  assert.equal(newerReleaseTag('  v1.1.0  ', '1.0.0'), 'v1.1.0');
});

test('githubReleasesLatestUrl：只放行 owner/repo', () => {
  assert.equal(
    githubReleasesLatestUrl('owner/hearthmate'),
    'https://api.github.com/repos/owner/hearthmate/releases/latest',
  );
  assert.equal(githubReleasesLatestUrl(''), undefined);
  assert.equal(githubReleasesLatestUrl('  '), undefined);
  assert.equal(githubReleasesLatestUrl('https://evil.example/x'), undefined);
  assert.equal(githubReleasesLatestUrl('owner/repo/extra'), undefined);
  assert.equal(updateSourceConfigured('owner/hearthmate'), true);
  assert.equal(updateSourceConfigured(''), false);
  assert.equal(updateSourceConfigured('https://evil.example/x'), false);
  assert.equal(githubReleaseTagName({ tag_name: 'v1.2.3' }), 'v1.2.3');
  assert.equal(githubReleaseTagName(null), undefined);
  assert.equal(githubReleaseTagName([]), undefined);
  assert.equal(updateCheckAllowed('https://api.github.com/repos/o/r/releases/latest', true), true);
  assert.equal(updateCheckAllowed(undefined, true), false);
  assert.equal(
    updateCheckAllowed('https://api.github.com/repos/o/r/releases/latest', false),
    false,
  );
  assert.equal(githubReleaseFetchOk(true), true);
  assert.equal(githubReleaseFetchOk(false), false);
  assert.equal(githubReleaseShouldNotify('v1.0.0'), true);
  assert.equal(githubReleaseShouldNotify(undefined), false);
  assert.deepEqual(githubReleasesFetchHeaders(), {
    Accept: 'application/vnd.github+json',
    'User-Agent': 'HearthMate',
  });
  assert.equal(UPDATE_CHECK_DELAY_MS, 10_000);
});
