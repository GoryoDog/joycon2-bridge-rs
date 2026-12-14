import { randomUUID } from 'node:crypto';
import { lstat, mkdir, rename, rm } from 'node:fs/promises';
import path from 'node:path';
import { downloadVerified, isMain, parseArgs, readManifest, repoRoot, run, verifyDriverDirectory } from './package-release-lib.mjs';

export async function prepareDriverBundle({ cache, output, extractor }) {
  const manifest = await readManifest();
  const files = manifest.usbip_win2.files;
  try {
    await lstat(output);
    await verifyDriverDirectory(output, files);
    return output;
  } catch (error) {
    if (error.code !== 'ENOENT') throw error;
  }
  const installer = await downloadVerified(manifest.usbip_win2.asset, cache);
  if (!extractor) {
    const target = path.join(repoRoot, 'dist/extractor-target');
    run('cargo', ['build', '--manifest-path', path.join(repoRoot, 'release/extractor/Cargo.toml'), '--locked', '--release', '--target-dir', target]);
    extractor = path.join(target, 'release', process.platform === 'win32' ? 'jc2-driver-extractor.exe' : 'jc2-driver-extractor');
  }
  await mkdir(path.dirname(output), { recursive: true });
  const temporary = `${output}.${randomUUID()}.partial`;
  try {
    // The extractor parses bytes only. The upstream installer is never a process.
    run(extractor, [installer, temporary]);
    await verifyDriverDirectory(temporary, files);
    await rename(temporary, output);
    return output;
  } finally {
    await rm(temporary, { recursive: true, force: true });
  }
}

if (isMain(import.meta.url)) {
  const options = parseArgs(process.argv.slice(2), ['cache', 'output', 'extractor']);
  prepareDriverBundle({
    cache: path.resolve(options.cache ?? path.join(repoRoot, 'dist/cache')),
    output: path.resolve(options.output ?? path.join(repoRoot, 'dist/driver-bundle')),
    extractor: options.extractor ? path.resolve(options.extractor) : undefined,
  }).then((directory) => console.log(`Verified four unchanged driver files: ${directory}`))
    .catch((error) => { console.error(error.message); process.exitCode = 1; });
}
