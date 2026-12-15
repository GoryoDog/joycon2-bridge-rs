import assert from 'node:assert/strict';
import test from 'node:test';
import { inflateRawSync } from 'node:zlib';
import { readFile } from 'node:fs/promises';
import path from 'node:path';
import { crc32, makeZip, readManifest, repoRoot, safeArchiveName } from './package-release-lib.mjs';
import {
  RUNTIME_DOCUMENTS, RUNTIME_REVIEW_ASSETS, assertReleaseAbsent, assertTagAbsent,
  discoverDraftRelease, sourceAllowed, validateReleaseReceipt, validateTagReceipt,
} from './package-release.mjs';
import { assertDemo } from './package-release-smoke.mjs';

test('ZIP uses the standard CRC-32 vector and deterministic sorted entries', () => {
  assert.equal(crc32(Buffer.from('123456789')), 0xcbf43926);
  const a = { name: 'LICENSE', data: Buffer.from('license text\n') };
  const b = { name: 'drivers/usbip-win2/usbip2_ude.inf', data: Buffer.from('unchanged driver bytes') };
  const zip = makeZip([b, a], 1_797_300_000);
  assert.deepEqual(zip, makeZip([a, b], 1_797_300_000));
  assert.equal(zip.readUInt32LE(0), 0x04034b50);
  assert.equal(zip.readUInt16LE(8), 8);
  const compressedSize = zip.readUInt32LE(18), nameLength = zip.readUInt16LE(26);
  assert.equal(zip.subarray(30, 30 + nameLength).toString(), 'drivers/usbip-win2/usbip2_ude.inf');
  assert.deepEqual(inflateRawSync(zip.subarray(30 + nameLength, 30 + nameLength + compressedSize)), b.data);
  assert.equal(zip.readUInt32LE(zip.length - 22), 0x06054b50);
  assert.equal(zip.readUInt16LE(zip.length - 12), 2);
});

test('ZIP refuses traversal, alternate Windows paths and case-colliding entries', () => {
  for (const name of ['../secret', 'a/../secret', '/absolute', 'a\\b', 'C:/file', 'a//b', 'a\0b']) {
    assert.throws(() => safeArchiveName(name), /Unsafe/);
  }
  assert.throws(() => makeZip([{ name: 'README.md', data: '' }, { name: 'readme.md', data: '' }], 1_797_300_000), /Duplicate/);
});

test('corresponding-source allowlist excludes local data and generated outputs', () => {
  for (const name of ['Cargo.lock', '.ael/system.k', 'crates/jc2-codec/fixtures/public-native-vectors.json', 'release/extractor/src/main.rs']) assert(sourceAllowed(name), name);
  for (const name of ['private/capture.json', 'research-inputs/capture.json', 'crates/jc2-codec/session.pcapng', 'release/extractor/target/a.exe', 'docs/.env', 'dist/app.exe', 'unreviewed.txt']) assert(!sourceAllowed(name), name);
});

test('offline GUI review links include matching simulated-preview images and metadata', async () => {
  const document = 'docs/design/verification.md';
  assert(RUNTIME_DOCUMENTS.includes(document));
  const text = await readFile(path.join(repoRoot, document), 'utf8');
  const links = [...text.matchAll(/\]\((screenshots\/[^)]+\.png)\)/g)].map((match) => match[1]);
  assert.equal(links.length, 7);
  const current = ['output-normal', 'optical-compact', 'presets-normal', 'sensors-normal', 'slider-scaled'];
  links.push(...current.map(name => 'rc5/' + name + '.png'));
  links.push('ub500/warning-compact.png', 'ub500/oem-normal.png', 'ub500/scanning-normal.png');
  links.push('rc10/output-normal.png');
  assert.equal(RUNTIME_REVIEW_ASSETS.length, 32);
  for (const link of links) {
    const image = path.posix.join(path.posix.dirname(document), link);
    const metadata = image.replace(/\.png$/, '.json');
    assert(RUNTIME_REVIEW_ASSETS.includes(image), image);
    assert(RUNTIME_REVIEW_ASSETS.includes(metadata), metadata);
    const png = await readFile(path.join(repoRoot, image));
    const information = JSON.parse(await readFile(path.join(repoRoot, metadata), 'utf8'));
    assert.deepEqual(png.subarray(0, 8), Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]));
    assert.equal(png.subarray(12, 16).toString('ascii'), 'IHDR');
    assert.equal(png.readUInt32BE(16), information.pixel_width);
    assert.equal(png.readUInt32BE(20), information.pixel_height);
    assert.equal(information.simulated_preview, true);
    assert.equal(information.hardware_accessed, false);
  }
});

test('packaged driver hashes agree with the runtime verification contract', async () => {
  const manifest = await readManifest();
  const runtime = await readFile(path.join(repoRoot, 'crates/jc2-output/src/installer.rs'), 'utf8');
  const extractor = await readFile(path.join(repoRoot, 'release/extractor/src/main.rs'), 'utf8');
  assert.deepEqual(Object.keys(manifest.usbip_win2.files).sort(), ['usbip2_filter.sys', 'usbip2_ude.cat', 'usbip2_ude.inf', 'usbip2_ude.sys']);
  for (const [name, hash] of Object.entries(manifest.usbip_win2.files)) {
    assert(runtime.includes(`"${name}"`), name);
    assert(runtime.includes(hash), `${name} hash`);
  }
  assert(extractor.includes(manifest.usbip_win2.asset.sha256));
});

function neutralDemo() {
  return {
    snapshot: { running: false, mock: true, hardware_verified: false, neutralized: true, held_keys: 0, phase: 'stopped', controllers: { 'joycon-left': { reports: 30 }, 'joycon-right': { reports: 30 } } },
    events: [{type: 'gamepad', state: {buttons: ['L','R']}}, {type: 'gamepad', state: {buttons: [], left: [2048,2048], right: [2048,2048], accel: [0,0,0], gyro: [0,0,0], left_accel: [0,0,0], left_gyro: [0,0,0], rails: [0,0]}}, { type: 'keyboard', pressed: [225] }, { type: 'mouse', buttons: 1, dx: 4, dy: -2 }, { type: 'keyboard', pressed: [] }, { type: 'mouse', buttons: 0, dx: 0, dy: 0 }],
  };
}

test('smoke acceptance rejects lost controller reports and held output', () => {
  assert.doesNotThrow(() => assertDemo(neutralDemo()));
  const missing = neutralDemo(); missing.snapshot.controllers['joycon-right'].reports = 29;
  assert.throws(() => assertDemo(missing));
  const held = neutralDemo(); held.events.at(-1).buttons = 1;
  assert.throws(() => assertDemo(held));
  const padHeld = neutralDemo(); padHeld.events[1].state.buttons.push('R');
  assert.throws(() => assertDemo(padHeld));
  const inflated = neutralDemo(); inflated.snapshot.hardware_verified = true;
  assert.throws(() => assertDemo(inflated));
});

test('publication requires an exact draft target and complete hash-matching uploads', () => {
  const commit = 'a'.repeat(40), hash = 'b'.repeat(64);
  const expected = { tag: 'v0.1.0-rc.2', commit, assets: { 'source.tar.gz': { size: 123, sha256: hash } } };
  const receipt = { tag_name: expected.tag, target_commitish: commit, draft: true, prerelease: true, assets: [{ name: 'source.tar.gz', state: 'uploaded', size: 123, digest: `sha256:${hash}` }] };
  assert.doesNotThrow(() => validateReleaseReceipt(receipt, expected));
  for (const changed of [
    { ...receipt, target_commitish: 'main' },
    { ...receipt, draft: false },
    { ...receipt, assets: [] },
    { ...receipt, assets: [{ ...receipt.assets[0], digest: `sha256:${'c'.repeat(64)}` }] },
  ]) assert.throws(() => validateReleaseReceipt(changed, expected));
});

test('draft discovery selects one exact release ID without reusing a historical draft', () => {
  const expected = { tag: 'v0.1.0-rc.2', commit: 'a'.repeat(40) };
  const current = { id: 202, tag_name: expected.tag, target_commitish: expected.commit, draft: true, prerelease: true };
  const historical = { id: 101, tag_name: 'v0.1.0-rc.1', target_commitish: 'b'.repeat(40), draft: true, prerelease: true };
  assert.equal(discoverDraftRelease([historical, current], expected), 202);
  assert.equal(discoverDraftRelease([[historical], [current]], expected), 202);
  assert.deepEqual(historical, { id: 101, tag_name: 'v0.1.0-rc.1', target_commitish: 'b'.repeat(40), draft: true, prerelease: true });
  assert.throws(() => discoverDraftRelease([historical], expected), /exactly one/);
  assert.throws(() => discoverDraftRelease([current, { ...current, id: 203 }], expected), /exactly one/);
  assert.throws(() => discoverDraftRelease([current, { ...current, id: 203, target_commitish: 'c'.repeat(40) }], expected), /exactly one/);
});

test('draft discovery refuses a wrong commit, published state, invalid ID or malformed list', () => {
  const expected = { tag: 'v0.1.0-rc.2', commit: 'a'.repeat(40) };
  const current = { id: 202, tag_name: expected.tag, target_commitish: expected.commit, draft: true, prerelease: true };
  for (const changed of [
    { ...current, target_commitish: 'main' },
    { ...current, target_commitish: 'b'.repeat(40) },
    { ...current, draft: false },
    { ...current, prerelease: false },
    { ...current, id: '202' },
    { ...current, id: 0 },
    { ...current, id: Number.MAX_SAFE_INTEGER + 1 },
  ]) assert.throws(() => discoverDraftRelease([changed], expected));
  for (const value of [{ message: 'Not Found' }, [null], [{ id: 202 }], [[[current]]]]) {
    assert.throws(() => discoverDraftRelease(value, expected));
  }
});

test('creation guards reject exact existing tags or releases but ignore unrelated historical names', () => {
  const tag = 'v0.1.0-rc.2';
  assert.doesNotThrow(() => assertTagAbsent([], tag));
  assert.doesNotThrow(() => assertTagAbsent([{ ref: 'refs/tags/v0.1.0-rc.1' }, { ref: `refs/tags/${tag}0` }], tag));
  assert.doesNotThrow(() => assertReleaseAbsent([[{ tag_name: 'v0.1.0-rc.1', draft: true }], [{ tag_name: `${tag}0`, draft: false }]], tag));
  assert.throws(() => assertTagAbsent([{ ref: `refs/tags/${tag}` }], tag), /already exists/);
  for (const draft of [true, false]) {
    assert.throws(() => assertReleaseAbsent([{ tag_name: tag, draft }], tag), /already uses this tag/);
  }
  assert.throws(() => assertTagAbsent({ message: 'Not Found' }, tag));
  assert.throws(() => assertReleaseAbsent([{ id: 202 }], tag));
});

test('published receipts retain exact release identity, source and all uploaded bytes', () => {
  const commit = 'a'.repeat(40), sourceHash = 'b'.repeat(64), runtimeHash = 'c'.repeat(64);
  const expected = {
    tag: 'v0.1.0-rc.2', commit, release_id: 202, draft: false,
    assets: { 'source.tar.gz': { id: 301, size: 123, sha256: sourceHash }, 'runtime.zip': { id: 302, size: 456, sha256: runtimeHash } },
  };
  const receipt = {
    id: 202, tag_name: expected.tag, target_commitish: commit, draft: false, prerelease: true,
    published_at: '2026-12-15T00:00:00Z',
    assets: [
      { id: 301, name: 'source.tar.gz', state: 'uploaded', size: 123, digest: `sha256:${sourceHash}` },
      { id: 302, name: 'runtime.zip', state: 'uploaded', size: 456, digest: `sha256:${runtimeHash}` },
    ],
  };
  assert.doesNotThrow(() => validateReleaseReceipt(receipt, expected));
  for (const changed of [
    { ...receipt, id: 203 },
    { ...receipt, tag_name: 'v0.1.0-rc.1' },
    { ...receipt, target_commitish: 'main' },
    { ...receipt, draft: true },
    { ...receipt, prerelease: false },
    { ...receipt, published_at: null },
    { ...receipt, published_at: 'invalid' },
    { ...receipt, assets: [receipt.assets[0]] },
    { ...receipt, assets: [receipt.assets[0], receipt.assets[0]] },
    { ...receipt, assets: [receipt.assets[0], { ...receipt.assets[1], id: 303 }] },
    { ...receipt, assets: [receipt.assets[0], { ...receipt.assets[1], state: 'starter' }] },
    { ...receipt, assets: [receipt.assets[0], { ...receipt.assets[1], size: 455 }] },
    { ...receipt, assets: [receipt.assets[0], { ...receipt.assets[1], digest: `sha256:${sourceHash}` }] },
  ]) assert.throws(() => validateReleaseReceipt(changed, expected));
});

test('published tag receipt must resolve directly to the exact verified source commit', () => {
  const expected = { tag: 'v0.1.0-rc.2', commit: 'a'.repeat(40) };
  const receipt = { ref: `refs/tags/${expected.tag}`, object: { type: 'commit', sha: expected.commit } };
  assert.doesNotThrow(() => validateTagReceipt(receipt, expected));
  for (const changed of [
    { ...receipt, ref: 'refs/tags/v0.1.0-rc.1' },
    { ...receipt, object: { type: 'commit', sha: 'b'.repeat(40) } },
    { ...receipt, object: { type: 'tag', sha: expected.commit } },
    { ...receipt, object: null },
  ]) assert.throws(() => validateTagReceipt(changed, expected));
});

test('installer provisions verified VIIPER output by default and never binds physical adapters', async () => {
  const manifest = await readManifest();
  const { sha256 } = await import('./package-release-lib.mjs');
  assert.deepEqual(Object.keys(manifest.firmware.files).sort(), ['LICENCE.rtlwifi_firmware.txt', 'rtl8761bu_config.bin', 'rtl8761bu_fw.bin']);
  for (const [name, hash] of Object.entries(manifest.firmware.files)) {
    assert.equal(sha256(await readFile(path.join(repoRoot, 'release/firmware', name))), hash);
  }
  const installer = await readFile(path.join(repoRoot, 'release/bridge.iss'), 'utf8');
  assert.match(installer, /postinstall nowait skipifsilent runasoriginaluser/);
  assert.doesNotMatch(installer, /winusb (bind|restore)|pnputil|powershell|cmd\.exe|\[Registry\]/i);
  const provision = installer.slice(installer.indexOf('function ProvisionOutput'), installer.indexOf('procedure CurStepChanged'));
  assert.match(provision, /GetSHA256OfFile\(Helper\)[\s\S]+GetSHA256OfFile\(Viiper\)[\s\S]+ExecAsOriginalUser\([\s\S]+if Code <> 0 then Exit;[\s\S]+Exec\(Helper, 'driver setup --installer', .*ewWaitUntilTerminated, Code\)/);
  assert.equal(installer.match(/driver setup/g)?.length, 1);
  assert.match(installer, /CurStep <> ssPostInstall[\s\S]+param:SKIPOUTPUT\|0[\s\S]+OutputResult := ProvisionOutput/);
  assert.match(installer, /function GetCustomSetupExitCode[\s\S]+Result := OutputResult;/);
  const smoke = await readFile(path.join(repoRoot, 'scripts/build-installer.ps1'), 'utf8');
  assert.equal(smoke.match(/Invoke-BridgeInstaller \$exe .*\/SKIPOUTPUT=1/g)?.length, 2);
});
