import fs from 'node:fs';
import path from 'node:path';

const HOST = 'opencluely.techycsr.dev';
const KEY = '7f9c3e2b1d4a8c5e9012f4a6b8d3c1e7';
const KEY_LOCATION = `https://${HOST}/${KEY}.txt`;
const ENDPOINT = 'https://api.indexnow.org/indexnow';

function urlsFromSitemap() {
  const smPath = path.resolve('dist/sitemap-0.xml');
  if (!fs.existsSync(smPath)) {
    throw new Error('dist/sitemap-0.xml not found. Run "npm run build" first.');
  }
  const xml = fs.readFileSync(smPath, 'utf8');
  return [...xml.matchAll(/<loc>([^<]+)<\/loc>/g)].map((m) => m[1].trim()).filter(Boolean);
}

const cliUrls = process.argv.slice(2).filter((u) => u.startsWith('http'));
const urlList = cliUrls.length > 0 ? cliUrls : urlsFromSitemap();

if (urlList.length === 0) {
  console.error('No URLs to submit.');
  process.exit(1);
}

const payload = {
  host: HOST,
  key: KEY,
  keyLocation: KEY_LOCATION,
  urlList,
};

const res = await fetch(ENDPOINT, {
  method: 'POST',
  headers: { 'Content-Type': 'application/json; charset=utf-8' },
  body: JSON.stringify(payload),
});

const text = await res.text();
console.log(`IndexNow status=${res.status} urls=${urlList.length} body=${text || '(empty)'}`);
if (!res.ok) process.exit(1);
