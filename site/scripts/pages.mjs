import { cpSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { dirname, join, posix } from 'node:path';
import { fileURLToPath } from 'node:url';

const REPO = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const OUT = join(REPO, 'site', 'src', 'content', 'docs');
const LOGOS = join(REPO, 'site', 'src', 'assets');
const PUBLIC = join(REPO, 'site', 'public');
const SOURCE = 'https://github.com/andreiyurik/iron-concept';
const SITE = 'https://andreiyurik.github.io/iron-concept';
const INK = '#1f2328';
const PAPER = '#e6edf3';
const FOLDERS = ['docs/guides', 'docs/guides/learn', 'docs/specs', 'docs/decisions'];
const SINGLE = ['docs/status.md', 'docs/glossary.md', 'docs/vision/why.md', 'docs/vision/honest-comparison.md', 'docs/business/roadmap.md'];
const HOME = 'docs/START-HERE.md';
const LONGEST_DESCRIPTION = 200;

const markdownIn = (folder) => readdirSync(join(REPO, folder)).filter((name) => name.endsWith('.md')).map((name) => `${folder}/${name}`);
const published = [...FOLDERS.flatMap(markdownIn), ...SINGLE];

const fileOf = (source) => source.replace(/^docs\//, '').replace(/README\.md$/, 'index.md');
const routeOf = (source) => (source === HOME ? '' : fileOf(source).replace(/(^|\/)index\.md$/, '$1').replace(/\.md$/, '/'));

function linkFrom(page, href) {
  if (/^([a-z]+:|#)/i.test(href)) return href;
  const [path, anchor] = href.split('#');
  const target = posix.join(posix.dirname(page), path).replace(/\/$/, '');
  if (!existsSync(join(REPO, target))) throw new Error(`${page}: ${href} leads nowhere`);
  const hash = anchor ? `#${anchor}` : '';
  if (published.includes(target) || target === HOME) {
    return `${posix.relative(`/${routeOf(page)}`, `/${routeOf(target)}`) || '.'}/${hash}`;
  }
  if (target.startsWith('docs/assets/')) return assetFrom(page, href);
  const kind = statSync(join(REPO, target)).isDirectory() ? 'tree' : 'blob';
  return `${SOURCE}/${kind}/main/${target}${hash}`;
}

function assetFrom(page, href) {
  if (/^https?:/.test(href)) return href;
  const target = posix.join(posix.dirname(page), href);
  if (!existsSync(join(REPO, target))) throw new Error(`${page}: ${href} leads nowhere`);
  return posix.relative(`/${routeOf(page)}`, `/${fileOf(target)}`);
}

function outsideCode(text, change) {
  return text
    .split(/(^```[\s\S]*?^```$)/m)
    .map((part, index) => (index % 2 ? part : change(part)))
    .join('');
}

const plain = (markdown) => markdown.replace(/\[([^\]]+)\]\([^)]+\)/g, '$1').replace(/[*`]/g, '').replace(/\s+/g, ' ').trim();

function describe(body) {
  const paragraph = body.split(/\n{2,}/).find((block) => /^[A-Za-z*`[]/.test(block.trim())) ?? '';
  const sentences = plain(paragraph).split(/(?<=[.!?]["')]?)\s+/);
  let text = sentences[0];
  for (const next of sentences.slice(1)) {
    if (text.length + next.length > LONGEST_DESCRIPTION) break;
    text = `${text} ${next}`;
  }
  return text.replace(/:$/, '.');
}

function pageOf(source) {
  const text = readFileSync(join(REPO, source), 'utf8').replace(/^---\n[\s\S]*?\n---\n/, '');
  const heading = text.match(/^# (.+)$/m);
  if (!heading) throw new Error(`${source}: no title`);
  const body = text.slice(heading.index + heading[0].length).trim();
  const linked = outsideCode(body, (part) =>
    part
      .replace(/(!?)\[([^\]]*)\]\(([^)\s]+)\)/g, (whole, image, text, href) => (image ? whole : `[${text}](${linkFrom(source, href)})`))
      .replace(/\s(src|srcset)="([^"]+)"/g, (_, attribute, href) => ` ${attribute}="${assetFrom(source, href)}"`),
  );
  const head = { title: plain(heading[1]), description: describe(body), editUrl: `${SOURCE}/edit/main/${source}` };
  const page = `---\n${Object.entries(head).map(([key, value]) => `${key}: ${JSON.stringify(value)}`).join('\n')}\n---\n\n${linked}\n`;
  return { ...head, page };
}

for (const folder of ['guides', 'specs', 'decisions', 'vision', 'business', 'assets']) rmSync(join(OUT, folder), { recursive: true, force: true });
for (const source of published) {
  const file = join(OUT, fileOf(source));
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, pageOf(source).page);
}
for (const copy of [join(OUT, 'assets'), join(PUBLIC, 'assets')]) cpSync(join(REPO, 'docs', 'assets'), copy, { recursive: true });
const mark = readFileSync(join(REPO, 'docs', 'assets', 'iron-mark.svg'), 'utf8');
mkdirSync(LOGOS, { recursive: true });
writeFileSync(join(LOGOS, 'mark-light.svg'), mark);
writeFileSync(join(LOGOS, 'mark-dark.svg'), mark.replaceAll(INK, PAPER));
writeFileSync(join(PUBLIC, 'favicon.svg'), mark);
const listed = published.filter((source) => !source.startsWith('docs/decisions/')).map((source) => ({ ...pageOf(source), url: `${SITE}/${routeOf(source)}` }));
writeFileSync(
  join(PUBLIC, 'llms.txt'),
  `# IRON\n\n> Open-source SCADA as text in Git. A prototype: it has never run on a real PLC or a real site.\n\n${listed.map(({ title, url, description }) => `- [${title}](${url}): ${description}`).join('\n')}\n`,
);
console.log(`${published.length} pages from docs/`);
const night = `<style>path{fill:${INK}}@media (prefers-color-scheme:dark){path{fill:${PAPER}}}</style>`;
writeFileSync(join(PUBLIC, 'favicon.svg'), mark.replace('</title>', `</title>${night}`));
