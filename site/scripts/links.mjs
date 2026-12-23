import { existsSync, readFileSync, readdirSync, statSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const DIST = join(dirname(fileURLToPath(import.meta.url)), '..', 'dist');
const BASE = '/iron-concept/';
const pages = readdirSync(DIST, { recursive: true }).filter((name) => name.endsWith('.html'));
const ids = new Map();

function idsOf(file) {
  if (!ids.has(file)) ids.set(file, new Set([...readFileSync(file, 'utf8').matchAll(/\sid="([^"]+)"/g)].map((m) => m[1])));
  return ids.get(file);
}

const broken = new Set();
for (const page of pages) {
  const at = new URL(page.replace(/index\.html$/, ''), `http://site${BASE}`);
  for (const [, , raw] of readFileSync(join(DIST, page), 'utf8').matchAll(/\s(href|src)="([^"]+)"/g)) {
    const url = new URL(raw.replaceAll('&amp;', '&'), at);
    if (url.host !== 'site') continue;
    let file = join(DIST, decodeURIComponent(url.pathname).slice(BASE.length));
    if (url.pathname.startsWith(BASE) && existsSync(file) && statSync(file).isDirectory()) file = join(file, 'index.html');
    const anchor = decodeURIComponent(url.hash.slice(1));
    if (!url.pathname.startsWith(BASE) || !existsSync(file)) broken.add(`${page}: ${raw}`);
    else if (anchor && !idsOf(file).has(anchor)) broken.add(`${page}: ${raw} has no such section`);
  }
}
for (const line of broken) console.error(line);
console.log(`${pages.length} pages, ${broken.size} broken links`);
process.exitCode = broken.size ? 1 : 0;
