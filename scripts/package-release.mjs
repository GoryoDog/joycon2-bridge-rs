import { mkdtemp, mkdir, readFile, readdir, rm, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { tmpdir } from 'node:os';
import {
  captured, downloadVerified, gzipFile, isMain, makeZip, parseArgs, readManifest,
  regularFile, repoRoot, run, safeArchiveName, sha256, verifyDriverDirectory, writeChecksums,
} from './package-release-lib.mjs';

const ROOT_SOURCES = new Set([
  'AGENTS.md', '.gitattributes', 'Cargo.toml', 'Cargo.lock', 'LICENSE', 'README.md', 'THIRD_PARTY_NOTICES.md',
  'rust-toolchain.toml', 'package.json', 'package-lock.json', '.gitignore',
]);
const SOURCE_PREFIXES = ['crates/', 'docs/', 'scripts/', 'release/', '.ael/', '.github/'];

// Explicit public documentation and review assets; never recurse into captures
// or local directories when building the runtime archive.
export const RUNTIME_DOCUMENTS = [
  'AGENTS.md',
  '.ael/system.k',
  'docs/setup.md',
  'docs/architecture.md',
  'docs/validation.md',
  'docs/work-items.md',
  'docs/ael/README.md',
  'docs/ael/acceptance.md',
  'docs/ael/local-validation.md',
  'docs/design/native-ui.md',
  'docs/design/verification.md',
  'docs/research/codec.md',
  'docs/research/pad.md',
  'docs/research/accuracy.md',
  'docs/research/calibration.md',
  'docs/research/joycon2-reports.md',
  'docs/research/report-evidence.md',
  'docs/research/codec-validation.md',
  'docs/research/native-upstream-notices.md',
  'release/VALIDATION.md',
];

export const RUNTIME_REVIEW_ASSETS = [
  'docs/design/ub500/oem-normal.png',
  'docs/design/ub500/oem-normal.json',
  'docs/design/ub500/scanning-normal.png',
  'docs/design/ub500/scanning-normal.json',
  'docs/design/rc10/output-normal.png',
  'docs/design/rc10/output-normal.json',
  'docs/design/ub500/warning-compact.png',
  'docs/design/ub500/warning-compact.json',
  ...['output-normal','optical-compact','presets-normal','sensors-normal','slider-scaled'].flatMap(name => [`docs/design/rc5/${name}.png`, `docs/design/rc5/${name}.json`]),
  'docs/design/screenshots/setup.png',
  'docs/design/screenshots/setup.json',
  'docs/design/screenshots/connected.png',
  'docs/design/screenshots/connected.json',
  'docs/design/screenshots/mode.png',
  'docs/design/screenshots/mode.json',
  'docs/design/screenshots/pressed.png',
  'docs/design/screenshots/pressed.json',
  'docs/design/screenshots/slider.png',
  'docs/design/screenshots/slider.json',
  'docs/design/screenshots/compact.png',
  'docs/design/screenshots/compact.json',
  'docs/design/screenshots/scaled.png',
  'docs/design/screenshots/scaled.json',
];

export function sourceAllowed(filename) {
  safeArchiveName(filename);
  if (filename.split('/').some((part) => ['target', 'dist', 'private', 'research-inputs', 'local-config', 'node_modules'].includes(part))) return false;
  if (/\.(pcap|pcapng|btmon|dmp|log)$/i.test(filename) || filename.split('/').some((part) => part.startsWith('.env'))) return false;
  return ROOT_SOURCES.has(filename) || SOURCE_PREFIXES.some((prefix) => filename.startsWith(prefix));
}

export function commitEvidence(commit, epoch) {
  if (!/^[a-f0-9]{40}$/.test(commit ?? '')) throw new Error('A full immutable source commit is required');
  const actual = captured('git', ['rev-parse', 'HEAD'], { cwd: repoRoot }).trim();
  if (actual !== commit) throw new Error('Source commit must match the checked-out HEAD');
  run('git', ['diff', '--quiet', 'HEAD', '--'], { cwd: repoRoot });
  const recordedEpoch = Number(captured('git', ['show', '-s', '--format=%ct', commit], { cwd: repoRoot }).trim());
  if (epoch !== undefined && Number(epoch) !== recordedEpoch) throw new Error('SOURCE_DATE_EPOCH must match the source commit');
  return recordedEpoch;
}

function flatRecords(value) {
  if (!Array.isArray(value)) throw new Error('Expected an API list or paginated list');
  const records = value.flat();
  if (records.some((record) => !record || typeof record !== 'object' || Array.isArray(record))) throw new Error('Malformed API list');
  return records;
}

export function assertReleaseAbsent(value, tag) {
  const releases = flatRecords(value);
  if (releases.some((release) => typeof release.tag_name !== 'string')) throw new Error('Malformed release list');
  if (releases.some((release) => release.tag_name === tag)) throw new Error('A release already uses this tag; refusing to replace it');
}

export function discoverDraftRelease(value, expected) {
  const releases = flatRecords(value);
  if (releases.some((release) => typeof release.tag_name !== 'string')) throw new Error('Malformed release list');
  const matches = releases.filter((release) => release.tag_name === expected.tag);
  if (matches.length !== 1) throw new Error('Expected exactly one release for the requested tag');
  const release = matches[0];
  if (!Number.isSafeInteger(release.id) || release.id <= 0 || release.target_commitish !== expected.commit
      || release.draft !== true || release.prerelease !== true) {
    throw new Error('The unique release is not the expected draft prerelease at the exact source commit');
  }
  return release.id;
}

export function assertTagAbsent(value, tag) {
  const refs = flatRecords(value);
  if (refs.some((ref) => typeof ref.ref !== 'string')) throw new Error('Malformed Git reference list');
  if (refs.some((ref) => ref.ref === `refs/tags/${tag}`)) throw new Error('The release tag already exists; refusing to publish');
}

export function validateTagReceipt(ref, expected) {
  if (ref.ref !== `refs/tags/${expected.tag}` || ref.object?.type !== 'commit' || ref.object.sha !== expected.commit) {
    throw new Error('Published Git tag does not point at the exact verified source commit');
  }
}

export function validateReleaseReceipt(receipt, expected) {
  const draft = expected.draft ?? true;
  if (receipt.tag_name !== expected.tag || receipt.target_commitish !== expected.commit
      || receipt.draft !== draft || receipt.prerelease !== true
      || (expected.release_id !== undefined && receipt.id !== expected.release_id)) {
    throw new Error('Release metadata does not match the requested state, ID, prerelease and exact source commit');
  }
  if (!draft && (typeof receipt.published_at !== 'string' || !Number.isFinite(Date.parse(receipt.published_at)))) {
    throw new Error('Published release has no valid publication timestamp');
  }
  if (!Array.isArray(receipt.assets) || receipt.assets.length !== Object.keys(expected.assets).length) {
    throw new Error('Release has a missing or unexpected asset');
  }
  const seen = new Set();
  for (const asset of receipt.assets) {
    const wanted = Object.hasOwn(expected.assets, asset.name) ? expected.assets[asset.name] : null;
    if (!wanted || seen.has(asset.name) || asset.state !== 'uploaded'
        || (wanted.id !== undefined && asset.id !== wanted.id)
        || asset.size !== wanted.size || asset.digest !== `sha256:${wanted.sha256}`) {
      throw new Error(`Uploaded asset does not match local bytes: ${asset.name}`);
    }
    seen.add(asset.name);
  }
}

function validationEvidence(requested) {
  const status = requested ?? 'IMPLEMENTED';
  if (!['IMPLEMENTED', 'MOCK_VERIFIED', 'CI_VERIFIED'].includes(status)) throw new Error('Unsupported validation status');
  if (status === 'CI_VERIFIED' && process.env.CI !== 'true') throw new Error('CI_VERIFIED may only be recorded by CI');
  const runUrl = process.env.GITHUB_RUN_ID
    ? `https://github.com/${process.env.GITHUB_REPOSITORY}/actions/runs/${process.env.GITHUB_RUN_ID}`
    : null;
  return {
    automated: status, hardware: 'NOT_RUN', hardware_verified: false,
    bluetooth_timing: 'NOT_RUN', signed_driver_loading: 'NOT_RUN', physical_device_coexistence: 'NOT_RUN',
    ci_run: runUrl,
  };
}

async function upstreamSources(manifest, cache) {
  return {
    viiper: await downloadVerified(manifest.viiper.source, cache),
    usbip: await downloadVerified(manifest.usbip_win2.source, cache),
  };
}

function upstreamLicense(archive, root) {
  return run('tar', ['-xOf', archive, `${root}/LICENSE.txt`], {
    stdio: ['ignore', 'pipe', 'inherit'], maxBuffer: 1024 * 1024,
  });
}

async function packageBinary(options) {
  if (!options.app || !options.drivers) throw new Error('binary requires --app and --drivers');
  const manifest = await readManifest();
  const epoch = commitEvidence(options.commit, options.epoch);
  const validation = validationEvidence(options.validation);
  const cache = path.resolve(options.cache ?? path.join(repoRoot, 'dist/cache'));
  const output = path.resolve(options.output ?? path.join(repoRoot, 'dist/release'));
  const drivers = path.resolve(options.drivers);
  await verifyDriverDirectory(drivers, manifest.usbip_win2.files);
  const sidecar = await downloadVerified(manifest.viiper.asset, cache);
  const sources = await upstreamSources(manifest, cache);
  const entries = [];
  async function add(name, file) { entries.push({ name, data: await regularFile(file) }); }
  await add('joycon2-bridge.exe', path.resolve(options.app));
  if (entries[0].data.subarray(0, 2).toString('ascii') !== 'MZ') throw new Error('The application must be a Windows PE executable');
  await add('viiper.exe', sidecar);
  for (const [name, hash] of Object.entries(manifest.firmware.files)) {
    const data = await regularFile(path.join(repoRoot, 'release/firmware', name));
    if (sha256(data) !== hash) throw new Error('Firmware checksum mismatch: ' + name);
    entries.push({ name: 'firmware/' + name, data });
  }
  for (const filename of Object.keys(manifest.usbip_win2.files)) await add(`drivers/usbip-win2/${filename}`, path.join(drivers, filename));
  for (const filename of ['README.md', 'LICENSE', 'THIRD_PARTY_NOTICES.md']) await add(filename, path.join(repoRoot, filename));
  for (const filename of [...RUNTIME_DOCUMENTS, ...RUNTIME_REVIEW_ASSETS]) await add(filename, path.join(repoRoot, filename));
  await add('RELEASE.md', path.join(repoRoot, 'release/README.md'));
  await add('RELEASE_NOTES.md', path.join(repoRoot, `release/notes-${manifest.release}.md`));
  entries.push({ name: 'licenses/VIIPER-LICENSE.txt', data: upstreamLicense(sources.viiper, manifest.viiper.source.archive_root) });
  entries.push({ name: 'licenses/usbip-win2-LICENSE.txt', data: upstreamLicense(sources.usbip, manifest.usbip_win2.source.archive_root) });
  const packagedManifest = {
    schema_version: 1, release: manifest.release, target: manifest.target, source_commit: options.commit,
    source_date_epoch: epoch, validation,
    components: {
      firmware: manifest.firmware,
      viiper: { version: manifest.viiper.version, commit: manifest.viiper.commit, sha256: manifest.viiper.asset.sha256 },
      usbip_win2: { version: manifest.usbip_win2.version, commit: manifest.usbip_win2.commit, installer_sha256: manifest.usbip_win2.asset.sha256, files: manifest.usbip_win2.files },
    },
    files: Object.fromEntries(entries.map(({ name, data }) => [name, { sha256: sha256(data), size: data.length }])),
  };
  entries.push({ name: 'release-manifest.json', data: Buffer.from(`${JSON.stringify(packagedManifest, null, 2)}\n`) });
  const filename = `joycon2-bridge-${manifest.release}-windows-x64.zip`;
  await mkdir(output, { recursive: true });
  await writeFile(path.join(output, filename), makeZip(entries, epoch), { flag: 'wx' });
  await writeChecksums(output, [filename]);
  console.log(`Packaged ${entries.length} allowlisted files: ${path.join(output, filename)}`);
}

function trackedSourceFiles(commit) {
  const listing = captured('git', ['ls-tree', '-r', '-z', commit], { cwd: repoRoot });
  const accepted = [];
  for (const entry of listing.split('\0').filter(Boolean)) {
    const tab = entry.indexOf('\t');
    const metadata = entry.slice(0, tab).split(' '), filename = entry.slice(tab + 1);
    if (!sourceAllowed(filename)) continue;
    if (!['100644', '100755'].includes(metadata[0]) || metadata[1] !== 'blob') {
      throw new Error(`Source archive refuses links or gitlinks: ${filename}`);
    }
    accepted.push(filename);
  }
  for (const filename of ['Cargo.toml', 'Cargo.lock', 'LICENSE', 'release/extractor/Cargo.lock']) {
    if (!accepted.includes(filename)) throw new Error(`Required source is not committed: ${filename}`);
  }
  return accepted.sort();
}

async function packageSources(options) {
  if (process.platform !== 'linux') throw new Error('Corresponding-source packaging uses GNU tar on Linux');
  const manifest = await readManifest();
  const epoch = commitEvidence(options.commit, options.epoch);
  const cache = path.resolve(options.cache ?? path.join(repoRoot, 'dist/cache'));
  const output = path.resolve(options.output ?? path.join(repoRoot, 'dist/release'));
  const sources = await upstreamSources(manifest, cache);
  const files = trackedSourceFiles(options.commit);
  await mkdir(output, { recursive: true });
  const temporary = await mkdtemp(path.join(tmpdir(), 'jc2-corresponding-source-'));
  const basename = `joycon2-bridge-${manifest.release}-corresponding-source`;
  const staged = path.join(temporary, basename);
  const project = path.join(staged, 'project');
  const upstream = path.join(staged, 'upstream');
  try {
    await mkdir(project, { recursive: true });
    await mkdir(upstream, { recursive: true });
    const snapshot = path.join(temporary, 'project.tar');
    run('git', ['archive', '--format=tar', '--output', snapshot, options.commit, '--', ...files], { cwd: repoRoot });
    run('tar', ['-xf', snapshot, '-C', project]);
    const vendorConfig = captured('cargo', ['vendor', '--locked', '--versioned-dirs', '--sync', 'release/extractor/Cargo.toml', 'vendor'], { cwd: project });
    await mkdir(path.join(project, '.cargo'));
    await writeFile(path.join(project, '.cargo/config.toml'), vendorConfig);
    for (const [name, archive] of Object.entries(sources)) {
      const directory = path.join(upstream, name);
      await mkdir(directory);
      run('tar', ['-xzf', archive, '--strip-components=1', '-C', directory]);
    }
    // Include the sidecar's linked module sources as well as go.mod/go.sum.
    run('go', ['mod', 'vendor'], { cwd: path.join(upstream, 'viiper'), env: { ...process.env, GOTOOLCHAIN: 'local' } });
    await writeFile(path.join(staged, 'SOURCE-MANIFEST.json'), `${JSON.stringify({
      schema_version: 1, source_commit: options.commit, source_date_epoch: epoch,
      rust_toolchain: manifest.rust_toolchain, viiper_go_toolchain: manifest.viiper.go_toolchain,
      upstream: { viiper: manifest.viiper, usbip_win2: manifest.usbip_win2, extractor: manifest.extractor },
      project_files: files, rust_dependencies: 'project/vendor', viiper_dependencies: 'upstream/viiper/vendor',
    }, null, 2)}\n`);
    await writeFile(path.join(staged, 'BUILDING.md'), `# Corresponding source\n\nSource commit: ${options.commit}\n\nUse Rust ${manifest.rust_toolchain} with the Windows MSVC SDK/toolchain. From project/ in Windows PowerShell, use the same static CRT flags and explicit target as the release build:\n\n    $env:RUSTFLAGS = '-C target-feature=+crt-static'\n    cargo build --release --locked --offline -p jc2-app --target x86_64-pc-windows-msvc\n\nThe executable is target/x86_64-pc-windows-msvc/release/joycon2-bridge.exe. Vendored crates and their licenses are in project/vendor; project/.cargo/config.toml selects them and contains no compiler-flag override. CI inspects the actual PE dependencies with the installed MSVC dumpbin /DEPENDENTS and rejects unbundled MSVC/debug CRT imports. The development-only extractor can be built under the same flags with cargo build --manifest-path release/extractor/Cargo.toml --locked --offline --target x86_64-pc-windows-msvc. Node 24 and the committed npm lock are used for AEL and release orchestration; they are not product dependencies.\n\nVIIPER ${manifest.viiper.version} source and vendored Go modules are in upstream/viiper. Use Go ${manifest.viiper.go_toolchain}, the upstream build instructions, and -mod=vendor. Its original GPL license is retained.\n\nusbip-win2 ${manifest.usbip_win2.version} source is in upstream/usbip with its BSD license. Its optional vcpkg build-tool submodule is microsoft/vcpkg at ${manifest.usbip_win2.vcpkg_commit}; the upstream Windows SDK/WDK build instructions apply. Microsoft-issued signatures cannot be reproduced by a source build. The release distributes unchanged upstream signed files and verifies their pinned hashes.\n\nThis source archive does not contain private captures, device identities, pairing keys, local settings, compiled application binaries, or test-signing configuration. Hardware acceptance remains NOT_RUN.\n`);
    const tarFile = path.join(temporary, `${basename}.tar`);
    run('tar', ['--sort=name', `--mtime=@${epoch}`, '--owner=0', '--group=0', '--numeric-owner', '--format=posix', '--pax-option=delete=atime,delete=ctime', '-cf', tarFile, '-C', temporary, basename]);
    const filename = `${basename}.tar.gz`;
    await gzipFile(tarFile, path.join(output, filename));
    await writeChecksums(output, [filename]);
    console.log(`Packaged committed sources and vendored runtime dependencies: ${path.join(output, filename)}`);
  } finally {
    await rm(temporary, { recursive: true, force: true });
  }
}

async function main(args) {
  const [command, ...rest] = args;
  const options = parseArgs(rest, ['app', 'drivers', 'cache', 'output', 'commit', 'epoch', 'validation', 'metadata', 'release-id', 'tag-ref']);
  if (command === 'binary') return packageBinary(options);
  if (command === 'sources') return packageSources(options);
  if (command === 'checksums') {
    const output = path.resolve(options.output ?? path.join(repoRoot, 'dist/release'));
    const manifest = await readManifest();
    const filenames = [
      `joycon2-bridge-${manifest.release}-windows-x64.zip`,
      `joycon2-bridge-${manifest.release}-windows-x64-setup.exe`,
      `joycon2-bridge-${manifest.release}-corresponding-source.tar.gz`,
    ];
    const entries = await readdir(output);
    if (entries.some((name) => name !== 'SHA256SUMS' && !filenames.includes(name))) throw new Error('Unexpected release output file');
    return writeChecksums(output, filenames);
  }
  if (['discover-draft', 'assert-release-absent', 'assert-tag-absent'].includes(command)) {
    if (!options.metadata) throw new Error('--metadata is required');
    const manifest = await readManifest();
    const metadata = JSON.parse(await readFile(options.metadata, 'utf8'));
    if (command === 'assert-release-absent') return assertReleaseAbsent(metadata, manifest.release);
    if (command === 'assert-tag-absent') return assertTagAbsent(metadata, manifest.release);
    if (!/^[a-f0-9]{40}$/.test(options.commit ?? '')) throw new Error('A full --commit is required');
    console.log(discoverDraftRelease(metadata, { tag: manifest.release, commit: options.commit }));
    return;
  }
  if (command === 'verify-receipt' || command === 'verify-published-receipt') {
    if (!options.metadata || !/^[a-f0-9]{40}$/.test(options.commit ?? '')) throw new Error('verify-receipt requires --metadata and a full --commit');
    const manifest = await readManifest();
    const output = path.resolve(options.output ?? path.join(repoRoot, 'dist/publish'));
    const filenames = [
      `joycon2-bridge-${manifest.release}-windows-x64.zip`,
      `joycon2-bridge-${manifest.release}-windows-x64-setup.exe`,
      `joycon2-bridge-${manifest.release}-corresponding-source.tar.gz`,
      'SHA256SUMS',
    ];
    const assets = {};
    for (const filename of filenames) {
      const data = await regularFile(path.join(output, filename));
      assets[filename] = { size: data.length, sha256: sha256(data) };
    }
    const releaseId = options['release-id'] === undefined ? undefined : Number(options['release-id']);
    if (releaseId !== undefined && (!Number.isSafeInteger(releaseId) || releaseId <= 0)) throw new Error('Invalid release ID');
    const draft = command === 'verify-receipt';
    if (!draft && releaseId === undefined) throw new Error('Published verification requires --release-id');
    validateReleaseReceipt(JSON.parse(await readFile(options.metadata, 'utf8')), { tag: manifest.release, commit: options.commit, release_id: releaseId, draft, assets });
    if (!draft) {
      if (!options['tag-ref']) throw new Error('Published verification requires --tag-ref');
      validateTagReceipt(JSON.parse(await readFile(options['tag-ref'], 'utf8')), { tag: manifest.release, commit: options.commit });
    }
    console.log(`Verified ${draft ? 'draft' : 'published'} prerelease target and all uploaded asset hashes`);
    return;
  }
  throw new Error('Usage: package-release.mjs binary|sources|checksums|discover-draft|assert-release-absent|assert-tag-absent|verify-receipt|verify-published-receipt [options]');
}

if (isMain(import.meta.url)) main(process.argv.slice(2)).catch((error) => { console.error(error.message); process.exitCode = 1; });
