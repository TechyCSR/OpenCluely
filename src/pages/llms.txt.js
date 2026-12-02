import { getCollection } from 'astro:content';

export async function GET() {
  const posts = (await getCollection('blog', ({ data }) => !data.draft)).sort(
    (a, b) => b.data.pubDate.valueOf() - a.data.pubDate.valueOf()
  );

  const lines = [
    '# OpenCluely V2',
    '> Free, open-source invisible AI desktop copilot built with Rust, Tauri v2, and Svelte 5.',
    '',
    '## Core Info',
    '- Website: https://opencluely.techycsr.dev/',
    '- Blog: https://opencluely.techycsr.dev/blog',
    '- GitHub: https://github.com/TechyCSR/OpenCluely',
    '- Author: TechyCSR (https://techycsr.dev)',
    '- Social: https://x.com/OpenCluely',
    '- License: MIT',
    '',
    '## Key Features',
    '- Invisible overlay on Zoom, Google Meet, Microsoft Teams, Discord, and OBS on Windows 10/11.',
    '- Captures both mic and speaker audio simultaneously using offline Whisper models or cloud keys.',
    '- Snap full screens (Ctrl+Shift+S) or snip any region box (Ctrl+Shift+A).',
    '- 7 BYOK AI routes: Gemini, OpenAI, Anthropic, Groq, OpenRouter, Ollama, Custom.',
    '- Dedicated Code Sidebar with one-click Copy and humanized Auto-Type.',
    '- Saved multi-chat history accessible with arrow keys until deleted.',
    '',
    '## Published Blog Articles',
    ...posts.map((p) => `- [${p.data.title}](https://opencluely.techycsr.dev/blog/${p.id}): ${p.data.quickAnswer}`),
    '',
    '## Legacy Edition',
    '- Electron v1 for macOS & Linux: https://github.com/TechyCSR/OpenCluely/tree/v1',
  ];

  return new Response(lines.join('\n') + '\n', {
    headers: { 'Content-Type': 'text/plain; charset=utf-8' },
  });
}
