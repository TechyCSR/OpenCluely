import fs from 'node:fs';
import path from 'node:path';
import { defineConfig } from 'astro/config';
import mdx from '@astrojs/mdx';
import sitemap from '@astrojs/sitemap';

function blogLastModMap() {
  const dir = path.resolve('src/content/blog');
  const map = new Map();
  let latestMs = 0;
  for (const file of fs.readdirSync(dir)) {
    if (!file.endsWith('.mdx') && !file.endsWith('.md')) continue;
    const raw = fs.readFileSync(path.join(dir, file), 'utf8');
    const updated = raw.match(/^updatedDate:\s*(\d{4}-\d{2}-\d{2})/m)?.[1];
    const pub = raw.match(/^pubDate:\s*(\d{4}-\d{2}-\d{2})/m)?.[1];
    const d = updated || pub;
    if (d) {
      const iso = new Date(`${d}T00:00:00Z`).toISOString();
      const slug = file.replace(/\.(mdx|md)$/, '');
      map.set(`/blog/${slug}`, iso);
      const ms = Date.parse(iso);
      if (ms > latestMs) latestMs = ms;
    }
  }
  return { map, latestIso: latestMs ? new Date(latestMs).toISOString() : new Date().toISOString() };
}

const { map: postDates, latestIso } = blogLastModMap();
const siteBuildIso = new Date().toISOString();

export default defineConfig({
  site: 'https://opencluely.techycsr.dev',
  output: 'static',
  trailingSlash: 'never',
  build: {
    format: 'directory',
  },
  integrations: [
    mdx(),
    sitemap({
      filter: (page) => !page.includes('/admin'),
      serialize(item) {
        const p = new URL(item.url).pathname;
        if (p === '/') {
          return { ...item, lastmod: siteBuildIso, changefreq: 'daily', priority: 1.0 };
        }
        if (p === '/blog') {
          return { ...item, lastmod: latestIso, changefreq: 'daily', priority: 0.9 };
        }
        const postMod = postDates.get(p);
        return {
          ...item,
          ...(postMod ? { lastmod: postMod } : {}),
          changefreq: 'weekly',
          priority: 0.8,
        };
      },
    }),
  ],
  markdown: {
    shikiConfig: {
      theme: 'github-dark',
      wrap: true,
    },
  },
});
