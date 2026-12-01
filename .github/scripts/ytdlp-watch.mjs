import { createHash } from 'node:crypto';
import { execFile } from 'node:child_process';
import { chmod, mkdtemp, readFile, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { promisify } from 'node:util';

const exec = promisify(execFile);
const pinPath = new URL('../../src-tauri/ytdlp.version', import.meta.url);
const videos = ['jNQXAC9IVRw', 'ueNY30Cs8Lk'];

function sha256(bytes) {
  return createHash('sha256').update(bytes).digest('hex');
}
function newer(left, right) {
  const parts = (value) => value.split('.').map((part) => Number(part));
  const a = parts(left);
  const b = parts(right);
  for (let i = 0; i < Math.max(a.length, b.length); i++) {
    if ((a[i] || 0) !== (b[i] || 0)) return (a[i] || 0) > (b[i] || 0);
  }
  return false;
}
async function download(url) {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`${url} -> ${response.status}`);
  return Buffer.from(await response.arrayBuffer());
}
async function smoke(bin) {
  for (const id of videos) {
    const { stdout } = await exec(bin, [
      '-J', '--no-download', '--no-warnings', '--no-playlist', '-f', 'bestaudio/best',
      `https://www.youtube.com/watch?v=${id}`,
    ], { timeout: 90_000, maxBuffer: 32 * 1024 * 1024 });
    const data = JSON.parse(stdout);
    const formats = Array.isArray(data.formats) ? data.formats : [];
    const audio = [...formats].reverse().find((format) =>
      format.url && format.acodec && format.acodec !== 'none' && format.vcodec === 'none') || data;
    if (!audio.url) throw new Error(`нет аудиопотока у ${id}`);
    const headers = { Range: 'bytes=0-1' };
    const source = audio.http_headers || data.http_headers || {};
    const referer = source.Referer || source.referer;
    const agent = source['User-Agent'] || source['user-agent'];
    if (referer) headers.Referer = referer;
    if (agent) headers['User-Agent'] = agent;
    const response = await fetch(audio.url, { headers });
    if (response.status !== 200 && response.status !== 206) {
      throw new Error(`${id}: поток ответил ${response.status}`);
    }
    await response.body?.cancel();
  }
}
async function binary(dir, version, name, expect) {
  const bytes = await download(`https://github.com/yt-dlp/yt-dlp/releases/download/${version}/${name}`);
  const digest = sha256(bytes);
  if (expect && digest !== expect) throw new Error(`${name}: хеш ${digest}`);
  const path = join(dir, name);
  await writeFile(path, bytes);
  if (!name.endsWith('.exe')) await chmod(path, 0o755);
  return { path, digest };
}

const pin = JSON.parse(await readFile(pinPath, 'utf8'));
const dir = await mkdtemp(join(tmpdir(), 'ytdlp-'));
const pinned = await binary(dir, pin.version, 'yt-dlp_linux', pin.linux_sha256);
try {
  await smoke(pinned.path);
} catch (error) {
  console.error(`закреплённый yt-dlp ${pin.version} не проходит проверку: ${error.message}`);
  process.exit(1);
}
console.log(`закреплённый yt-dlp ${pin.version} играет оба ролика`);

const latest = await fetch('https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest', {
  headers: { Accept: 'application/vnd.github+json' },
}).then((response) => response.json());
const version = String(latest.tag_name || '').replace(/^v/, '');
if (!version || !newer(version, pin.version)) {
  console.log(`новее ${pin.version} нет`);
  process.exit(0);
}
const candidate = await binary(dir, version, 'yt-dlp_linux');
const windows = await binary(dir, version, 'yt-dlp.exe');
try {
  await smoke(candidate.path);
} catch (error) {
  console.error(`yt-dlp ${version} не проходит ту же проверку: ${error.message}`);
  process.exit(0);
}
await writeFile(pinPath, JSON.stringify({
  version,
  linux_sha256: candidate.digest,
  windows_sha256: windows.digest,
}, null, 2) + '\n');
console.log(`версия обновлена до ${version}`);
