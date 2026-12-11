import { getCollection } from 'astro:content';

export async function GET() {
  const posts = (await getCollection('blog', ({ data }) => !data.draft)).sort(
    (a, b) => b.data.pubDate.valueOf() - a.data.pubDate.valueOf()
  );

  const sections = [
    '# OpenCluely V2 - Extended AI Search Guide',
    '> Free open-source Cluely alternative, screen-share invisible AI overlay, and offline Whisper AI interview assistant.',
    '',
    '## Overview',
    'OpenCluely V2 is an MIT-licensed Windows desktop AI copilot rebuilt in Tauri v2, Rust, and Svelte 5 (latest v2.0.4).',
    'It excludes its windows from screen capture in Zoom, Google Meet, Microsoft Teams, Discord, and OBS via SetWindowDisplayAffinity (WDA_EXCLUDEFROMCAPTURE).',
    'It captures both microphone and system loopback audio (WASAPI), supports offline Whisper + local Ollama with zero data leaving the PC, includes Tap-to-Type code injection, signed in-app auto-updates, encrypts keys in Windows Credential Manager, and collects zero telemetry.',
    '',
    '## Shortcuts',
    '- Ctrl+Shift+S: Snap full screen',
    '- Ctrl+Shift+A: Snip region box',
    '- Alt+R: Start/stop voice capture',
    '- Ctrl+Shift+V: Hide or show overlay',
    '- Alt+A: Toggle click-through mode',
    '- Ctrl+Alt+Q: Panic clear',
    '- Alt+S: Toggle solid or glass mode',
    '- Ctrl+,: Open Preferences',
    '',
    '## Articles & Deep Dives',
    ...posts.flatMap((p) => [
      `### ${p.data.title}`,
      `- URL: https://opencluely.techycsr.dev/blog/${p.id}`,
      `- Category: ${p.data.category}`,
      `- Published: ${p.data.pubDate.toISOString().slice(0, 10)}`,
      `- Summary: ${p.data.quickAnswer}`,
      '',
    ]),
  ];

  return new Response(sections.join('\n'), {
    headers: { 'Content-Type': 'text/plain; charset=utf-8' },
  });
}
