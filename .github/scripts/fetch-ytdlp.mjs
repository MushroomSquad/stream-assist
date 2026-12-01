import { createHash } from 'node:crypto';
import { chmodSync, existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '../..');
const pin = JSON.parse(readFileSync(join(root, 'src-tauri/ytdlp.version'), 'utf8'));
const linux = process.platform !== 'win32';
if (process.arch !== 'x64') throw new Error(`yt-dlp is bundled for x64, not ${process.arch}`);
const asset = linux ? 'yt-dlp_linux' : 'yt-dlp.exe';
const expect = linux ? pin.linux_sha256 : pin.windows_sha256;
const triple = linux ? 'x86_64-unknown-linux-gnu' : 'x86_64-pc-windows-msvc';
const dest = join(root, 'src-tauri/binaries', `yt-dlp-${triple}${linux ? '' : '.exe'}`);
const hash = (bytes) => createHash('sha256').update(bytes).digest('hex');

if (existsSync(dest) && hash(readFileSync(dest)) === expect) process.exit(0);
const url = `https://github.com/yt-dlp/yt-dlp/releases/download/${pin.version}/${asset}`;
const response = await fetch(url);
if (!response.ok) throw new Error(`${url} ${response.status}`);
const bytes = Buffer.from(await response.arrayBuffer());
const got = hash(bytes);
if (got !== expect) throw new Error(`yt-dlp hash ${got}`);
mkdirSync(dirname(dest), { recursive: true });
writeFileSync(dest, bytes);
if (linux) chmodSync(dest, 0o755);
console.log(`yt-dlp ${pin.version}`);
