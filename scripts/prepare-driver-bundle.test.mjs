import assert from 'node:assert/strict';
import test from 'node:test';
import { mkdtemp, mkdir, readdir, readFile, rm, symlink, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { downloadVerified, sha256, verifyDriverDirectory, verifyFile } from './package-release-lib.mjs';

async function temporary(testContext) {
  const directory = await mkdtemp(path.join(tmpdir(), 'jc2-release-test-'));
  testContext.after(() => rm(directory, { recursive: true, force: true }));
  return directory;
}

test('corrupt cached assets fail without fetching or overwriting', async (t) => {
  const cache = await temporary(t);
  const filename = path.join(cache, 'asset.bin');
  await writeFile(filename, 'corrupt');
  let fetched = false;
  const asset = { filename: 'asset.bin', url: 'https://example.invalid/asset', sha256: sha256('expected') };
  await assert.rejects(downloadVerified(asset, cache, async () => { fetched = true; throw new Error('must not fetch'); }), /SHA-256 mismatch/);
  assert.equal(fetched, false);
  assert.equal(await readFile(filename, 'utf8'), 'corrupt');
});

test('a bad download is never promoted to a cached asset', async (t) => {
  const cache = await temporary(t);
  const asset = { filename: 'asset.bin', url: 'https://example.invalid/asset', sha256: sha256('expected') };
  await assert.rejects(downloadVerified(asset, cache, async () => new Response('wrong')), /SHA-256 mismatch/);
  assert.deepEqual(await readdir(cache), []);
  const filename = await downloadVerified(asset, cache, async () => new Response('expected'));
  assert.equal(await readFile(filename, 'utf8'), 'expected');
});

test('driver bundles reject the global filter INF and changed signed bytes', async (t) => {
  const directory = await temporary(t);
  const names = ['usbip2_ude.inf', 'usbip2_ude.sys', 'usbip2_ude.cat', 'usbip2_filter.sys'];
  const pins = Object.fromEntries(names.map((name) => [name, sha256(`unchanged ${name}`)]));
  for (const name of names) await writeFile(path.join(directory, name), `unchanged ${name}`);
  await verifyDriverDirectory(directory, pins);
  await writeFile(path.join(directory, 'usbip2_filter.inf'), 'broad registration is excluded');
  await assert.rejects(verifyDriverDirectory(directory, pins), /only the four/);
  await rm(path.join(directory, 'usbip2_filter.inf'));
  await writeFile(path.join(directory, 'usbip2_ude.inf'), 'edited INF');
  await assert.rejects(verifyDriverDirectory(directory, pins), /SHA-256 mismatch/);
});

test('asset verification rejects directories and symlinks', async (t) => {
  const directory = await temporary(t);
  await mkdir(path.join(directory, 'directory'));
  await assert.rejects(verifyFile(path.join(directory, 'directory'), { sha256: sha256('x') }), /ordinary file/);
  await writeFile(path.join(directory, 'target'), 'x');
  try {
    await symlink(path.join(directory, 'target'), path.join(directory, 'link'));
  } catch (error) {
    if (error.code === 'EPERM') return; // Windows runner without symlink privilege still tests directories.
    throw error;
  }
  await assert.rejects(verifyFile(path.join(directory, 'link'), { sha256: sha256('x') }), /ordinary file/);
});
