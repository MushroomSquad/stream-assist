import { readFile, writeFile } from 'node:fs/promises';

const root = new URL('../../', import.meta.url);

function nextPatch(version) {
  const parts = version.split('.').map((part) => Number(part));
  if (parts.length !== 3 || parts.some((part) => !Number.isInteger(part))) {
    throw new Error(`версия ${version}`);
  }
  parts[2] += 1;
  return parts.join('.');
}
function replaceOnce(text, pattern, replacer) {
  let done = false;
  const next = text.replace(pattern, (...args) => {
    if (done) return args[0];
    done = true;
    return replacer(...args);
  });
  if (!done) throw new Error(String(pattern));
  return next;
}

if (process.argv[2] === '--self-check') {
  if (nextPatch('0.4.2') !== '0.4.3') throw new Error('patch');
  const sample = '"name": "stream-assist",\n  "version": "0.4.2",';
  const bumped = replaceOnce(
    sample,
    /("name": "stream-assist",\n {2}"version": ")[^"]+"/,
    (_, prefix) => `${prefix}0.4.3"`,
  );
  if (bumped !== '"name": "stream-assist",\n  "version": "0.4.3",') throw new Error('lock');
  console.log('ok');
  process.exit(0);
}

const pin = JSON.parse(await readFile(new URL('src-tauri/ytdlp.version', root), 'utf8'));
const pkgPath = new URL('package.json', root);
const pkg = JSON.parse(await readFile(pkgPath, 'utf8'));
const next = nextPatch(pkg.version);
pkg.version = next;
await writeFile(pkgPath, `${JSON.stringify(pkg, null, 2)}\n`);

const lockPath = new URL('package-lock.json', root);
let lock = await readFile(lockPath, 'utf8');
lock = replaceOnce(
  lock,
  /("name": "stream-assist",\n {2}"version": ")[^"]+"/,
  (_, prefix) => `${prefix}${next}"`,
);
lock = replaceOnce(
  lock,
  /("": \{\n {6}"name": "stream-assist",\n {6}"version": ")[^"]+"/,
  (_, prefix) => `${prefix}${next}"`,
);
await writeFile(lockPath, lock);

const cargoPath = new URL('src-tauri/Cargo.toml', root);
let cargo = await readFile(cargoPath, 'utf8');
cargo = replaceOnce(cargo, /^version = "[^"]+"/m, () => `version = "${next}"`);
await writeFile(cargoPath, cargo);

const cargoLockPath = new URL('src-tauri/Cargo.lock', root);
let cargoLock = await readFile(cargoLockPath, 'utf8');
cargoLock = replaceOnce(
  cargoLock,
  /(name = "stream-assist"\nversion = ")[^"]+"/,
  (_, prefix) => `${prefix}${next}"`,
);
await writeFile(cargoLockPath, cargoLock);

const confPath = new URL('src-tauri/tauri.conf.json', root);
let conf = await readFile(confPath, 'utf8');
conf = replaceOnce(conf, /"version": "[^"]+"/, () => `"version": "${next}"`);
await writeFile(confPath, conf);

const today = new Date().toISOString().slice(0, 10);
const note = `## [${next}] — ${today}\n\n### Изменено\n- Закреплённый yt-dlp обновлён до ${pin.version}.\n\n`;
const logPath = new URL('CHANGELOG.md', root);
let log = await readFile(logPath, 'utf8');
const marker = '## [Unreleased]\n\n';
log = log.includes(marker)
  ? log.replace(marker, `${note}${marker}`)
  : log.replace('# Изменения\n\n', `# Изменения\n\n${note}`);
const link = `[${next}]: https://github.com/MushroomSquad/stream-assist/releases/tag/v${next}\n`;
if (!log.includes(link)) log += link;
await writeFile(logPath, log);
console.log(next);
