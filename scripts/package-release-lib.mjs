import { createHash, randomUUID } from 'node:crypto';
import { constants, createReadStream, createWriteStream } from 'node:fs';
import { access, lstat, mkdir, readFile, readdir, rename, rm, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawnSync } from 'node:child_process';
import { deflateRawSync, createGzip } from 'node:zlib';
import { pipeline } from 'node:stream/promises';

export const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
export const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex');

export async function readManifest() {
  return JSON.parse(await readFile(path.join(repoRoot, 'release/upstream-assets.json'), 'utf8'));
}

export function parseArgs(args, allowed) {
  const result = {};
  for (let i = 0; i < args.length; i += 2) {
    const key = args[i];
    if (!key?.startsWith('--') || !allowed.includes(key.slice(2)) || args[i + 1] === undefined
        || args[i + 1].startsWith('--') || Object.hasOwn(result, key.slice(2))) {
      throw new Error(`Invalid or duplicate option: ${key}`);
    }
    result[key.slice(2)] = args[i + 1];
  }
  return result;
}

export function run(executable, args, options = {}) {
  const result = spawnSync(executable, args, { stdio: 'inherit', shell: false, ...options });
  if (result.error) throw result.error;
  if (result.status !== 0) throw new Error(`${executable} exited ${result.status ?? result.signal}`);
  return result.stdout;
}

export function captured(executable, args, options = {}) {
  return run(executable, args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'inherit'], maxBuffer: 64 * 1024 * 1024, ...options });
}

export async function regularFile(filename) {
  const info = await lstat(filename);
  if (!info.isFile()) throw new Error(`Expected an ordinary file: ${filename}`);
  return readFile(filename);
}

export async function verifyFile(filename, expected) {
  const data = await regularFile(filename);
  if (expected.size !== undefined && data.length !== expected.size) throw new Error(`Size mismatch: ${filename}`);
  if (!/^[a-f0-9]{64}$/.test(expected.sha256) || sha256(data) !== expected.sha256) {
    throw new Error(`SHA-256 mismatch: ${filename}`);
  }
  return data;
}

export async function downloadVerified(asset, cache, fetcher = fetch) {
  if (path.basename(asset.filename) !== asset.filename || !/^https:\/\//.test(asset.url)) {
    throw new Error('Asset must use an HTTPS URL and a single safe filename');
  }
  await mkdir(cache, { recursive: true });
  const destination = path.join(cache, asset.filename);
  try {
    await lstat(destination);
    await verifyFile(destination, asset);
    return destination;
  } catch (error) {
    if (error.code !== 'ENOENT') throw error;
  }
  const temporary = `${destination}.${randomUUID()}.partial`;
  try {
    const response = await fetcher(asset.url, { signal: AbortSignal.timeout(120_000) });
    if (!response.ok) throw new Error(`Download failed: HTTP ${response.status} for ${asset.url}`);
    const data = Buffer.from(await response.arrayBuffer());
    if (data.length > 128 * 1024 * 1024) throw new Error('Asset exceeds the download bound');
    await writeFile(temporary, data, { flag: 'wx' });
    await verifyFile(temporary, asset);
    // Refuse to replace a concurrently created cache entry with unverified data.
    try {
      await access(destination, constants.F_OK);
      await verifyFile(destination, asset);
    } catch (error) {
      if (error.code !== 'ENOENT') throw error;
      await rename(temporary, destination);
    }
    return destination;
  } finally {
    await rm(temporary, { force: true });
  }
}

export async function verifyDriverDirectory(directory, files) {
  const info = await lstat(directory);
  if (!info.isDirectory()) throw new Error('Driver bundle must be an ordinary directory');
  const names = (await readdir(directory)).sort();
  const expected = Object.keys(files).sort();
  if (JSON.stringify(names) !== JSON.stringify(expected)) {
    throw new Error('Driver bundle must contain only the four allowlisted files');
  }
  for (const name of expected) await verifyFile(path.join(directory, name), { sha256: files[name] });
}

export function safeArchiveName(name) {
  if (!name || name.includes('\\') || name.includes('\0') || path.posix.isAbsolute(name)
      || name.split('/').some((part) => !part || part === '.' || part === '..')
      || !/^[\x20-\x7e]+$/.test(name) || /^[A-Za-z]:/.test(name)) {
    throw new Error(`Unsafe archive name: ${JSON.stringify(name)}`);
  }
  return name;
}

const crcTable = Uint32Array.from({ length: 256 }, (_, index) => {
  let value = index;
  for (let i = 0; i < 8; i++) value = (value & 1) ? 0xedb88320 ^ (value >>> 1) : value >>> 1;
  return value >>> 0;
});

export function crc32(bytes) {
  let crc = 0xffffffff;
  for (const byte of bytes) crc = crcTable[(crc ^ byte) & 0xff] ^ (crc >>> 8);
  return (crc ^ 0xffffffff) >>> 0;
}

// Small deterministic ZIP writer for the explicit binary allowlist. No ZIP64 or links.
export function makeZip(entries, epoch) {
  const date = new Date(epoch * 1000);
  if (!Number.isSafeInteger(epoch) || date.getUTCFullYear() < 1980 || date.getUTCFullYear() > 2107) {
    throw new Error('ZIP timestamp must be an integer epoch in 1980..2107');
  }
  const time = (date.getUTCHours() << 11) | (date.getUTCMinutes() << 5) | (date.getUTCSeconds() >> 1);
  const day = ((date.getUTCFullYear() - 1980) << 9) | ((date.getUTCMonth() + 1) << 5) | date.getUTCDate();
  const local = [], central = [], seen = new Set();
  let offset = 0;
  for (const entry of [...entries].sort((a, b) => a.name.localeCompare(b.name, 'en'))) {
    const name = safeArchiveName(entry.name);
    if (seen.has(name.toLowerCase())) throw new Error(`Duplicate archive entry: ${name}`);
    seen.add(name.toLowerCase());
    const nameBytes = Buffer.from(name, 'utf8');
    const data = Buffer.from(entry.data);
    const compressed = deflateRawSync(data, { level: 9 });
    if (data.length > 0xffffffff || compressed.length > 0xffffffff || offset > 0xffffffff) throw new Error('ZIP64 is not supported');
    const crc = crc32(data);
    const header = Buffer.alloc(30);
    header.writeUInt32LE(0x04034b50, 0); header.writeUInt16LE(20, 4);
    header.writeUInt16LE(0x800, 6); header.writeUInt16LE(8, 8);
    header.writeUInt16LE(time, 10); header.writeUInt16LE(day, 12);
    header.writeUInt32LE(crc, 14); header.writeUInt32LE(compressed.length, 18); header.writeUInt32LE(data.length, 22);
    header.writeUInt16LE(nameBytes.length, 26);
    local.push(header, nameBytes, compressed);
    const directory = Buffer.alloc(46);
    directory.writeUInt32LE(0x02014b50, 0); directory.writeUInt16LE(20, 4); directory.writeUInt16LE(20, 6);
    directory.writeUInt16LE(0x800, 8); directory.writeUInt16LE(8, 10);
    directory.writeUInt16LE(time, 12); directory.writeUInt16LE(day, 14);
    directory.writeUInt32LE(crc, 16); directory.writeUInt32LE(compressed.length, 20); directory.writeUInt32LE(data.length, 24);
    directory.writeUInt16LE(nameBytes.length, 28); directory.writeUInt32LE(offset, 42);
    central.push(directory, nameBytes);
    offset += header.length + nameBytes.length + compressed.length;
  }
  if (entries.length > 0xffff) throw new Error('Too many ZIP entries');
  const centralData = Buffer.concat(central), end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0); end.writeUInt16LE(entries.length, 8); end.writeUInt16LE(entries.length, 10);
  end.writeUInt32LE(centralData.length, 12); end.writeUInt32LE(offset, 16);
  return Buffer.concat([...local, centralData, end]);
}

export async function gzipFile(input, output) {
  await pipeline(createReadStream(input), createGzip({ level: 9 }), createWriteStream(output, { flags: 'wx' }));
}

export async function writeChecksums(output, filenames) {
  const lines = [];
  for (const filename of [...filenames].sort()) {
    if (path.basename(filename) !== filename) throw new Error('Checksum list accepts basenames only');
    lines.push(`${sha256(await regularFile(path.join(output, filename)))}  ${filename}`);
  }
  await writeFile(path.join(output, 'SHA256SUMS'), `${lines.join('\n')}\n`);
}

export function isMain(url) {
  return process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(url);
}
