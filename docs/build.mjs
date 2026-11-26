// Builds the documentation site into _site/ from README.md, so the README stays the one source:
// the README as a page with a contents sidebar, the demo running live, the browser files to
// download, and the Rust API (cargo doc, built beforehand into target/doc).
//
//   sh tools/build-web.sh && cargo doc --no-deps -p openachievements -p openachievements-native
//   cd docs && npm ci && node build.mjs     # then serve _site/
import { readFileSync, writeFileSync, mkdirSync, cpSync, rmSync, existsSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Marked } from 'marked';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const out = join(root, '_site');
const repo = 'https://github.com/sirmmo/openachievements';

const slug = (text) => text.toLowerCase().replace(/<[^>]+>/g, '').replace(/&[a-z]+;/g, '')
  .replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '');

// The README, less its title (the page header has it) and its link to this site, with ids on
// headings for the sidebar.
const readme = readFileSync(join(root, 'README.md'), 'utf8').replace(/^# .*\n+/, '')
  .replace(/^Documentation, a live demo.*\n+/m, '');
const toc = [];
const marked = new Marked({
  renderer: {
    heading({ tokens, depth }) {
      const html = this.parser.parseInline(tokens);
      const id = slug(html);
      if (depth <= 3) toc.push({ depth, id, html });
      return `<h${depth} id="${id}"><a class="anchor" href="#${id}" aria-hidden="true">#</a>${html}</h${depth}>\n`;
    },
  },
});
// Tables scroll sideways on a phone rather than widening the page.
const body = marked.parse(readme).replaceAll('<table>', '<div class="table"><table>').replaceAll('</table>', '</table></div>');
const [intro, ...rest] = body.split(/(?=<h2 )/);
const nav = toc.map((t) => `<a class="d${t.depth}" href="#${t.id}">${t.html.replace(/<\/?code>/g, '')}</a>`).join('\n');

const { version } = readFileSync(join(root, 'Cargo.toml'), 'utf8').match(/^version = "(?<version>[^"]+)"/m).groups;
const page = readFileSync(join(root, 'docs/template.html'), 'utf8')
  .replaceAll('{{repo}}', repo)
  .replaceAll('{{version}}', version)
  .replace('{{intro}}', intro)
  .replace('{{nav}}', nav)
  .replace('{{content}}', rest.join(''));

rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });
writeFileSync(join(out, 'index.html'), page);
cpSync(join(root, 'docs/style.css'), join(out, 'style.css'));
writeFileSync(join(out, '.nojekyll'), '');

// The browser files, to download, and used by the demo.
for (const f of ['openachievements.js', 'openachievements.wasm']) {
  const src = join(root, 'dist', f);
  if (!existsSync(src)) throw new Error(`${src} is missing: run sh tools/build-web.sh first`);
  cpSync(src, join(out, f));
}

// The demo, pointed at the files above.
mkdirSync(join(out, 'demo'));
cpSync(join(root, 'examples/demo/achievements.json'), join(out, 'demo/achievements.json'));
writeFileSync(join(out, 'demo/index.html'),
  readFileSync(join(root, 'examples/demo/index.html'), 'utf8').replaceAll('../../dist/', '../'));

// The Rust API, when built.
const api = join(root, 'target/doc');
if (existsSync(join(api, 'openachievements'))) cpSync(api, join(out, 'api'), { recursive: true });
else console.warn('no target/doc: the API link will be missing');

console.log(`_site: openachievements ${version}, ${toc.length} sections`);
