import assert from 'node:assert/strict';
import test from 'node:test';
import { releases, resolveDownload, selectInstaller } from '../src/lib/releases.ts';

function release(version: string, day: number) {
  const name = `clipp-rs-${version}-windows-x64-setup.exe`;
  return {
    tag_name: 'v' + version,
    draft: false,
    prerelease: version.includes('-'),
    published_at: `2026-12-0${day}T08:30:00Z`,
    assets: [
      {
        state: 'uploaded',
        name,
        browser_download_url: `${releases}/download/v${version}/${name}`,
      },
    ],
  };
}

const stable = release('0.1.0', 2);
const beta = release('0.2.0-beta.1', 4);

test('selects by publication time including prereleases, skipping drafts and missing uploads', async () => {
  const data = [
    { ...release('0.3.0', 6), draft: true },
    stable,
    beta,
    release('0.0.1', 1),
    { ...release('0.2.0', 5), assets: [] },
  ];
  const url = await resolveDownload(async (path, options) => {
    assert.equal(path, 'https://api.github.com/repos/ohne-b/clipp-rs/releases?per_page=100');
    assert.equal(options?.credentials, 'omit');
    return Response.json(data);
  });
  assert.equal(url, beta.assets[0]!.browser_download_url);
});

test('continues past releases without setup using the same API and timeout', async () => {
  const paths: string[] = [];
  const signals: unknown[] = [];
  const url = await resolveDownload(async (path, options) => {
    paths.push(String(path));
    signals.push(options?.signal);
    return paths.length === 1
      ? Response.json([{ ...stable, assets: [] }], {
          headers: { Link: '<https://evil.example/>; rel="next"' },
        })
      : Response.json([beta]);
  });
  assert.equal(url, beta.assets[0]!.browser_download_url);
  assert.deepEqual(paths, [
    'https://api.github.com/repos/ohne-b/clipp-rs/releases?per_page=100',
    'https://api.github.com/repos/ohne-b/clipp-rs/releases?per_page=100&page=2',
  ]);
  assert.ok(signals[0] instanceof AbortSignal);
  assert.equal(signals[0], signals[1]);
});

test('accepts only the matching published Windows x64 setup attachment', () => {
  const asset = beta.assets[0]!;
  for (const invalid of [
    null,
    {},
    { ...asset, state: 'new' },
    { ...asset, name: asset.name + '.minisig' },
    ...['?redirect=x', '#fragment', '.minisig'].map((suffix) => ({
      ...asset,
      browser_download_url: asset.browser_download_url + suffix,
    })),
    ...['evil.example', 'github.com@evil.example', 'user@github.com'].map((host) => ({
      ...asset,
      browser_download_url: asset.browser_download_url.replace('github.com', host),
    })),
    { ...asset, browser_download_url: asset.browser_download_url.replace('ohne-b', 'other') },
    { ...asset, browser_download_url: stable.assets[0]!.browser_download_url },
  ]) {
    assert.equal(
      selectInstaller([{ ...beta, assets: [invalid] }, stable]),
      stable.assets[0]!.browser_download_url,
    );
  }
  assert.equal(
    selectInstaller([{ ...beta, published_at: 'invalid' }, { ...beta, tag_name: '../' }, null]),
    null,
  );
});

test('falls back to releases on empty, malformed, rate limited or unavailable responses', async () => {
  for (const response of [
    Response.json([]),
    Response.json({}),
    new Response('oops'),
    new Response(null, { status: 403 }),
  ]) {
    assert.equal(await resolveDownload(async () => response), releases);
  }
  assert.equal(
    await resolveDownload(async () => {
      throw new Error('offline');
    }),
    releases,
  );
});
