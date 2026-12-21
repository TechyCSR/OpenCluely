import { ANNOUNCEMENT_CONFIG } from '../config/announcement';

function escapeXml(str) {
  return String(str)
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&apos;');
}

function estimateTextWidth(str, fontSize = 13.5) {
  const scale = fontSize / 13.5;
  let w = 0;
  for (const ch of str) {
    if ('ilIjtf1.,:;|! '.includes(ch)) w += 4.1;
    else if ('()-[]/\\'.includes(ch)) w += 4.9;
    else if ('mwMWGOQ@#%&'.includes(ch)) w += 10.6;
    else if (ch >= 'A' && ch <= 'Z') w += 8.6;
    else if (ch >= '0' && ch <= '9') w += 7.5;
    else w += 7.2;
  }
  return Math.ceil(w * scale);
}

export async function GET() {
  const cfg = ANNOUNCEMENT_CONFIG;
  const messages = cfg.items.map((s) => s.trim()).filter(Boolean).slice(0, 2);

  if (!cfg.enabled || messages.length === 0) {
    const emptySvg = '<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1" viewBox="0 0 1 1"/>';
    return new Response(emptySvg, {
      headers: { 'Content-Type': 'image/svg+xml; charset=utf-8' },
    });
  }

  const W = 880;
  const H = 42;
  const gap = 58;
  const markerGap = 15;
  const dur = Math.max(10, Number(cfg.speedSeconds) || 24);

  const itemsLayout = messages.map((text, idx) => {
    const textW = estimateTextWidth(text, 13.5);
    return { idx, text, textW, totalW: markerGap + textW + gap };
  });

  const pairWidth = itemsLayout.reduce((acc, it) => acc + it.totalW, 0);
  const repeatCount = Math.max(2, Math.ceil((W * 2.2) / pairWidth));
  const cy = 21.5;

  const nodes = [];
  let cursorX = 0;
  for (let rep = 0; rep < repeatCount; rep++) {
    for (const item of itemsLayout) {
      const mx = cursorX;
      if (item.idx === 0) {
        nodes.push(
          `<circle cx="${mx + 4}" cy="${cy}" r="3.6" fill="#10b981" filter="url(#glowEmerald)">` +
            `<animate attributeName="opacity" values="1;0.45;1" dur="2.2s" repeatCount="indefinite"/>` +
          `</circle>`
        );
      } else {
        const cx = mx + 4;
        nodes.push(
          `<rect x="${cx - 3.2}" y="${cy - 3.2}" width="6.4" height="6.4" rx="1.2" fill="#38bdf8" ` +
            `transform="rotate(45 ${cx} ${cy})" filter="url(#glowCyan)"/>`
        );
      }
      nodes.push(
        `<text x="${mx + markerGap}" y="${cy + 4.5}" fill="#e2e8f0" font-size="13.5" font-weight="600" ` +
          `font-family="-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,Helvetica,Arial,sans-serif" ` +
          `letter-spacing="0.15">${escapeXml(item.text)}</text>`
      );
      cursorX += item.totalW;
    }
  }

  const svg = `<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}" role="img" aria-label="${escapeXml(messages.join(' - '))}">
  <defs>
    <linearGradient id="bgGrad" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0%" stop-color="#111d24"/>
      <stop offset="55%" stop-color="#0a1118"/>
      <stop offset="100%" stop-color="#06090e"/>
    </linearGradient>
    <linearGradient id="sheenGrad" x1="0" y1="0" x2="1" y2="0">
      <stop offset="0%" stop-color="#10b981" stop-opacity="0.06"/>
      <stop offset="50%" stop-color="#38bdf8" stop-opacity="0.12"/>
      <stop offset="100%" stop-color="#10b981" stop-opacity="0.06"/>
    </linearGradient>
    <linearGradient id="borderGrad" x1="0" y1="0" x2="1" y2="0">
      <stop offset="0%" stop-color="#10b981" stop-opacity="0.38"/>
      <stop offset="50%" stop-color="#38bdf8" stop-opacity="0.58"/>
      <stop offset="100%" stop-color="#10b981" stop-opacity="0.38"/>
    </linearGradient>
    <linearGradient id="topHighlight" x1="0" y1="0" x2="1" y2="0">
      <stop offset="0%" stop-color="#ffffff" stop-opacity="0.03"/>
      <stop offset="50%" stop-color="#ffffff" stop-opacity="0.18"/>
      <stop offset="100%" stop-color="#ffffff" stop-opacity="0.03"/>
    </linearGradient>
    <linearGradient id="fadeMaskGrad" x1="0" y1="0" x2="1" y2="0">
      <stop offset="0%" stop-color="#000000"/>
      <stop offset="5.5%" stop-color="#ffffff"/>
      <stop offset="94.5%" stop-color="#ffffff"/>
      <stop offset="100%" stop-color="#000000"/>
    </linearGradient>
    <mask id="edgeFade">
      <rect x="0" y="0" width="${W}" height="${H}" fill="url(#fadeMaskGrad)"/>
    </mask>
    <filter id="glowEmerald" x="-80%" y="-80%" width="260%" height="260%">
      <feGaussianBlur stdDeviation="2.2" result="b"/>
      <feMerge><feMergeNode in="b"/><feMergeNode in="SourceGraphic"/></feMerge>
    </filter>
    <filter id="glowCyan" x="-80%" y="-80%" width="260%" height="260%">
      <feGaussianBlur stdDeviation="2" result="b"/>
      <feMerge><feMergeNode in="b"/><feMergeNode in="SourceGraphic"/></feMerge>
    </filter>
    <clipPath id="pillClip">
      <rect x="1.5" y="1.5" width="${W - 3}" height="${H - 3}" rx="12"/>
    </clipPath>
  </defs>

  <g clip-path="url(#pillClip)">
    <rect x="1.5" y="1.5" width="${W - 3}" height="${H - 3}" rx="12" fill="url(#bgGrad)"/>
    <rect x="1.5" y="1.5" width="${W - 3}" height="${H - 3}" rx="12" fill="url(#sheenGrad)"/>
    <rect x="10" y="2.5" width="${W - 20}" height="1" fill="url(#topHighlight)"/>

    <g mask="url(#edgeFade)">
      <g>
        ${nodes.join('\n        ')}
        <animateTransform
          attributeName="transform"
          type="translate"
          from="0 0"
          to="-${pairWidth} 0"
          dur="${dur}s"
          repeatCount="indefinite"/>
      </g>
    </g>
  </g>

  <rect x="1.5" y="1.5" width="${W - 3}" height="${H - 3}" rx="12" fill="none" stroke="url(#borderGrad)" stroke-width="1.25"/>
</svg>
`;

  return new Response(svg, {
    headers: {
      'Content-Type': 'image/svg+xml; charset=utf-8',
      'Cache-Control': 'public, max-age=300',
    },
  });
}
