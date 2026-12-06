import katex from 'katex';
import { Marked, Renderer } from 'marked';

export interface RenderedMarkdown {
  html: string;
  codeBlocks: Array<{ language: string; code: string }>;
}

export interface MarkdownRenderOptions {
  stripCodeBlocksToSidebar?: boolean;
}

const MATH_TOKEN_PREFIX = 'OPENCLUELY_MATH_TOKEN_';

function escapeHtml(raw: string): string {
  return raw
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;')
    .replaceAll("'", '&#39;');
}

function sanitizeHref(href: string | null | undefined): string | null {
  if (!href) return null;
  const trimmed = href.trim();
  if (/^https?:\/\//i.test(trimmed)) {
    return trimmed;
  }
  return null;
}

function renderLatexExpression(expr: string, displayMode: boolean): string {
  try {
    return katex.renderToString(expr.trim(), {
      displayMode,
      throwOnError: false,
      strict: 'ignore',
    });
  } catch {
    return escapeHtml(expr);
  }
}

/**
 * Extracts LaTeX spans outside fenced and inline code so Marked never mangles underscores or asterisks.
 */
function protectMathSegments(markdown: string): {
  text: string;
  placeholders: string[];
} {
  const placeholders: string[] = [];
  const stash = (expr: string, displayMode: boolean) => {
    const idx = placeholders.length;
    placeholders.push(renderLatexExpression(expr, displayMode));
    return `${MATH_TOKEN_PREFIX}${idx}_END`;
  };

  // Split by fenced code blocks and inline code spans first so `$HOME` / `$1` stay literal.
  const codeAwareSplit = markdown.split(/(```[\s\S]*?```|`[^`\n]+`)/g);
  const transformed = codeAwareSplit
    .map((segment, index) => {
      if (index % 2 === 1) {
        return segment;
      }

      let out = segment.replace(/\$\$([\s\S]+?)\$\$/g, (_, expr: string) => stash(expr, true));
      out = out.replace(/\\\[([\s\S]+?)\\\]/g, (_, expr: string) => stash(expr, true));
      out = out.replace(/\\\((.+?)\\\)/g, (_, expr: string) => stash(expr, false));
      out = out.replace(/(?<!\\)\$([^\s$][^$\n]*?[^\s$]|[^\s$])\$/g, (_, expr: string) =>
        stash(expr, false)
      );
      return out;
    })
    .join('');

  return { text: transformed, placeholders };
}

/**
 * Renders untrusted LLM Markdown into sanitized HTML with KaTeX math and indexed copyable code blocks.
 */
export function renderAssistantMarkdown(
  source: string,
  options: MarkdownRenderOptions = {}
): RenderedMarkdown {
  if (!source.trim()) {
    return { html: '', codeBlocks: [] };
  }

  const codeBlocks: Array<{ language: string; code: string }> = [];
  const { text, placeholders } = protectMathSegments(source);

  const renderer = new Renderer();
  renderer.html = ({ text: rawHtml }) => escapeHtml(rawHtml);
  // A plain function, not an arrow: marked copies it onto its own renderer and binds `this`.
  renderer.link = function (this: Renderer, { href, title, text: linkText, tokens, autolink }) {
    // The label is untrusted model text. Render its inline tokens (as marked itself does), so
    // raw HTML inside `[...]` goes through the escaping `html` renderer above.
    const label = autolink ? escapeHtml(linkText) : this.parser.parseInline(tokens);
    const safeUrl = sanitizeHref(href);
    const titleAttr = title ? ` title="${escapeHtml(title)}"` : '';
    if (!safeUrl) {
      return `<span>${label}</span>`;
    }
    return `<a href="${escapeHtml(safeUrl)}"${titleAttr} target="_blank" rel="noreferrer noopener" class="text-emerald-300 underline decoration-emerald-400/40 hover:text-emerald-200">${label}</a>`;
  };
  renderer.code = ({ text: codeText, lang }) => {
    const index = codeBlocks.length;
    const normalizedLang = (lang ?? 'text').trim().toLowerCase() || 'text';
    codeBlocks.push({ language: normalizedLang, code: codeText });
    if (options.stripCodeBlocksToSidebar) {
      return '';
    }
    return [
      `<div class="hud-code-block group relative my-3 rounded-lg border border-white/10 bg-black/50 overflow-hidden" data-code-index="${index}">`,
      `<div class="flex items-center justify-between px-3 py-1.5 border-b border-white/10 bg-white/[0.03] text-[11px] text-slate-400 font-mono">`,
      `<span>${escapeHtml(normalizedLang)}</span>`,
      `<div class="flex items-center gap-1.5">`,
      `<button type="button" data-action="copy-code" data-code-index="${index}" class="px-2 py-0.5 rounded bg-white/10 hover:bg-white/20 text-slate-200 transition-colors cursor-pointer">Copy</button>`,
      `<button type="button" data-action="type-code" data-code-index="${index}" class="px-2 py-0.5 rounded bg-emerald-500/20 hover:bg-emerald-500/35 text-emerald-200 transition-colors cursor-pointer" title="Humanized Auto-Type (Esc stops)">Type</button>`,
      `</div>`,
      `</div>`,
      `<pre class="p-3 overflow-x-auto text-[12px] leading-relaxed font-mono text-slate-100"><code class="language-${escapeHtml(normalizedLang)}">${escapeHtml(codeText)}</code></pre>`,
      `</div>`,
    ].join('');
  };

  const parser = new Marked({
    gfm: true,
    breaks: false,
    renderer,
  });

  let html = parser.parse(text) as string;
  placeholders.forEach((renderedMath, idx) => {
    html = html.replaceAll(`${MATH_TOKEN_PREFIX}${idx}_END`, () => renderedMath);
  });

  return { html, codeBlocks };
}
