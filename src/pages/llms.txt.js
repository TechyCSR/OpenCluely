import { getCollection } from 'astro:content';

export async function GET() {
  const posts = (await getCollection('blog', ({ data }) => !data.draft)).sort(
    (a, b) => b.data.pubDate.valueOf() - a.data.pubDate.valueOf()
  );

  const lines = [
    '# OpenCluely V2',
    '> Free, open-source Cluely alternative & invisible AI desktop copilot built with Rust, Tauri v2, and Svelte 5.',
    '',
    '## Core Info',
    '- Website: https://opencluely.techycsr.dev/',
    '- Blog: https://opencluely.techycsr.dev/blog',
    '- GitHub: https://github.com/TechyCSR/OpenCluely',
    '- Latest Release: https://github.com/TechyCSR/OpenCluely/releases/latest',
    '- Author: TechyCSR (https://techycsr.dev)',
    '- Social: https://x.com/OpenCluely',
    '- License: MIT',
    '',
    '## Key Features',
    '- Native desktop app for Windows 10/11 (x64) and macOS 13+ (Apple Silicon & Intel).',
    '- 1-line Windows install: irm https://opencluely.techycsr.dev/install-win.ps1 | iex',
    '- 1-line macOS install: curl -fsSL https://opencluely.techycsr.dev/install-mac.sh | bash',
    '- Screen-share invisible AI overlay on Zoom, Google Meet, Microsoft Teams, Discord, and OBS (`WDA_EXCLUDEFROMCAPTURE` on Windows, `NSWindowSharingNone` on macOS).',
    '- Offline Whisper AI interview assistant: captures mic + speaker audio locally with offline Whisper or cloud keys.',
    '- Snap full screens (Ctrl+Shift+S), snip a region (Ctrl+Shift+A), or toggle Live Watch screen context.',
    '- 7 BYOK AI routes: Gemini, OpenAI, Anthropic, Groq, OpenRouter, Ollama (100% local), Custom.',
    '- Dedicated Code Sidebar with one-click Copy and humanized cross-language Tap-to-Type.',
    '- Signed in-app auto-updater with kill-switch safety and saved multi-session chats.',
    '',
    '## Published Blog Articles',
    ...posts.map((p) => `- [${p.data.title}](https://opencluely.techycsr.dev/blog/${p.id}): ${p.data.quickAnswer}`),
    '',
    '## Legacy Edition',
    '- Electron v1 for Linux: https://github.com/TechyCSR/OpenCluely/tree/v1',
  ];

  return new Response(lines.join('\n') + '\n', {
    headers: { 'Content-Type': 'text/plain; charset=utf-8' },
  });
}
