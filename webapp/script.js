/* OpenCluely V2 — minimalist client script */
(function () {
  var REPO = 'TechyCSR/OpenCluely';
  var CACHE_PREFIX = 'oc_v2_cache_';
  var CACHE_TTL = 10 * 60 * 1000;

  /* ---------- Utilities ---------- */
  function fmtNum(n) {
    if (n == null || isNaN(n)) return '—';
    return n >= 1000 ? (n / 1000).toFixed(1).replace(/\.0$/, '') + 'k' : String(n);
  }
  function fmtBytes(b) {
    if (!b) return '';
    var mb = b / (1024 * 1024);
    return (mb >= 10 ? mb.toFixed(0) : mb.toFixed(2)) + ' MB';
  }
  function fmtAgo(iso) {
    var d = Math.max(0, Math.floor((Date.now() - new Date(iso).getTime()) / 86400000));
    if (d === 0) return 'today';
    if (d === 1) return 'yesterday';
    if (d < 30) return d + 'd ago';
    var m = Math.floor(d / 30);
    return m < 12 ? m + 'mo ago' : Math.floor(m / 12) + 'y ago';
  }
  function cacheGet(k) {
    try {
      var raw = localStorage.getItem(CACHE_PREFIX + k);
      if (!raw) return null;
      var obj = JSON.parse(raw);
      return Date.now() - obj.t < CACHE_TTL ? obj.v : null;
    } catch (_) { return null; }
  }
  function cacheSet(k, v) {
    try { localStorage.setItem(CACHE_PREFIX + k, JSON.stringify({ t: Date.now(), v: v })); } catch (_) {}
  }
  function getJSON(url, key) {
    var cached = cacheGet(key);
    if (cached) return Promise.resolve(cached);
    return fetch(url).then(function (r) {
      if (!r.ok) throw new Error('HTTP ' + r.status);
      return r.json();
    }).then(function (d) { cacheSet(key, d); return d; });
  }
  function el(tag, cls, text) {
    var node = document.createElement(tag);
    if (cls) node.className = cls;
    if (text != null) node.textContent = text;
    return node;
  }
  function svgIcon(id, cls) {
    var svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    svg.setAttribute('class', cls ? 'ic ' + cls : 'ic');
    svg.setAttribute('aria-hidden', 'true');
    var use = document.createElementNS('http://www.w3.org/2000/svg', 'use');
    use.setAttribute('href', '#' + id);
    svg.appendChild(use);
    return svg;
  }

  /* ---------- GitHub stars & total downloads ---------- */
  getJSON('https://api.github.com/repos/' + REPO, 'repo').then(function (r) {
    if (typeof r.stargazers_count === 'number') {
      var s = fmtNum(r.stargazers_count);
      var navStars = document.getElementById('nav-stars');
      var heroStars = document.getElementById('hero-stars');
      if (navStars) navStars.textContent = s;
      if (heroStars) heroStars.textContent = s;
    }
  }).catch(function () {});

  getJSON('https://img.shields.io/github/downloads/' + REPO + '/total.json', 'total_dl').then(function (d) {
    var msg = d && (d.message || d.value);
    var navDl = document.getElementById('nav-dl');
    if (msg && navDl) navDl.textContent = msg;
  }).catch(function () {});

  /* ---------- Mobile drawer ---------- */
  var menuBtn = document.getElementById('menu-btn');
  var drawer = document.getElementById('mobile-drawer');
  if (menuBtn && drawer) {
    menuBtn.addEventListener('click', function () {
      var open = drawer.classList.toggle('open');
      menuBtn.setAttribute('aria-expanded', open ? 'true' : 'false');
      var use = menuBtn.querySelector('use');
      if (use) use.setAttribute('href', open ? '#i-close' : '#i-menu');
    });
    drawer.querySelectorAll('a').forEach(function (a) {
      a.addEventListener('click', function () {
        drawer.classList.remove('open');
        menuBtn.setAttribute('aria-expanded', 'false');
        var use = menuBtn.querySelector('use');
        if (use) use.setAttribute('href', '#i-menu');
      });
    });
  }

  /* ---------- Scroll reveal ---------- */
  var reveals = document.querySelectorAll('.reveal');
  if ('IntersectionObserver' in window) {
    var io = new IntersectionObserver(function (entries) {
      entries.forEach(function (e) {
        if (e.isIntersecting) { e.target.classList.add('in'); io.unobserve(e.target); }
      });
    }, { threshold: 0.1 });
    reveals.forEach(function (r) { io.observe(r); });
  } else {
    reveals.forEach(function (r) { r.classList.add('in'); });
  }

  /* ---------- 3D mouse tilt on hero mock ---------- */
  var tilt = document.getElementById('tilt');
  if (tilt && window.matchMedia && !window.matchMedia('(prefers-reduced-motion: reduce)').matches) {
    var stage = tilt.parentElement;
    stage.addEventListener('mousemove', function (e) {
      var rect = stage.getBoundingClientRect();
      var x = (e.clientX - rect.left) / rect.width - 0.5;
      var y = (e.clientY - rect.top) / rect.height - 0.5;
      tilt.style.transform = 'rotateY(' + (x * 9) + 'deg) rotateX(' + (-y * 7) + 'deg)';
    });
    stage.addEventListener('mouseleave', function () {
      tilt.style.transform = 'rotateY(0deg) rotateX(0deg)';
    });
  }

  /* ---------- Looping typewriter code demo in hero ---------- */
  var typeTarget = document.getElementById('type-code');
  if (typeTarget) {
    var TOKENS = [
      { cls: 'tok-k', t: 'class ' }, { cls: 'tok-t', t: 'LRUCache' }, { t: ' {\n' },
      { cls: 'tok-k', t: '  constructor' }, { t: '(cap) {\n' },
      { t: '    this.cap = cap;\n' },
      { t: '    this.map = ' }, { cls: 'tok-k', t: 'new ' }, { cls: 'tok-t', t: 'Map' }, { t: '();\n' },
      { t: '  }\n' },
      { cls: 'tok-k', t: '  get' }, { t: '(key) {\n' },
      { cls: 'tok-k', t: '    if ' }, { t: '(!this.map.has(key)) ' }, { cls: 'tok-k', t: 'return ' }, { cls: 'tok-n', t: '-1' }, { t: ';\n' },
      { t: '    const v = this.map.get(key);\n' },
      { t: '    this.map.delete(key);\n' },
      { t: '    this.map.set(key, v);\n' },
      { cls: 'tok-k', t: '    return ' }, { t: 'v;\n' },
      { t: '  }\n}' }
    ];
    var flat = [];
    TOKENS.forEach(function (tok) {
      for (var i = 0; i < tok.t.length; i++) flat.push({ ch: tok.t[i], cls: tok.cls || '' });
    });
    var idx = 0, caret = el('span', 'caret');
    typeTarget.appendChild(caret);
    function tick() {
      if (idx < flat.length) {
        var step = flat[idx++];
        var prev = caret.previousSibling;
        if (prev && prev.nodeType === 1 && prev.className === step.cls && step.cls) {
          prev.textContent += step.ch;
        } else if (step.cls) {
          typeTarget.insertBefore(el('span', step.cls, step.ch), caret);
        } else {
          typeTarget.insertBefore(document.createTextNode(step.ch), caret);
        }
        setTimeout(tick, step.ch === '\n' ? 75 : 22);
      } else {
        setTimeout(function () {
          while (typeTarget.firstChild && typeTarget.firstChild !== caret) typeTarget.removeChild(typeTarget.firstChild);
          idx = 0;
          tick();
        }, 3200);
      }
    }
    if (window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches) {
      TOKENS.forEach(function (tok) {
        typeTarget.insertBefore(tok.cls ? el('span', tok.cls, tok.t) : document.createTextNode(tok.t), caret);
      });
    } else {
      tick();
    }
  }

  /* ---------- OS detection + GitHub releases ---------- */
  function detectOS() {
    var ua = (navigator.userAgent || '').toLowerCase();
    if (ua.indexOf('win') !== -1) return 'windows';
    if (ua.indexOf('mac') !== -1) return 'macos';
    if (ua.indexOf('linux') !== -1 || ua.indexOf('x11') !== -1) return 'linux';
    return 'windows';
  }

  var PLATFORMS = [
    {
      id: 'windows-nsis',
      label: 'Windows 10 / 11 (x64)',
      icon: 'i-windows',
      note: 'OpenCluely V2 native Rust + Tauri NSIS installer (~6 MiB). Zero VC++ DLL dependency & bundled WebView2 bootstrapper.',
      match: function (n) { return n.endsWith('.exe') && n.indexOf('blockmap') === -1; }
    },
    {
      id: 'checksums',
      label: 'SHA-256 Checksums',
      icon: 'i-shield',
      note: 'Verify installer integrity in PowerShell with Get-FileHash before running.',
      match: function (n) { return n.indexOf('sha256') !== -1 || n.endsWith('.txt'); }
    }
  ];

  function renderRelease(rel) {
    var verWrap = document.getElementById('dl-version');
    var recWrap = document.getElementById('dl-recommend');
    var grid = document.getElementById('dl-grid');
    var foot = document.getElementById('dl-foot');
    var loading = document.getElementById('dl-loading');

    verWrap.innerHTML = '';
    var tag = el('span', 'tag');
    tag.appendChild(el('span', 'dot'));
    tag.appendChild(document.createTextNode(' ' + (rel.tag_name || 'v2.0.0') + ' '));
    if (rel.published_at) tag.appendChild(el('span', 'when', '· released ' + fmtAgo(rel.published_at)));
    verWrap.appendChild(tag);
    verWrap.classList.remove('hidden');

    var assets = rel.assets || [];
    var os = detectOS();
    var winExe = assets.find(function (a) {
      var n = (a.name || '').toLowerCase();
      return n.endsWith('.exe') && n.indexOf('blockmap') === -1;
    });

    recWrap.innerHTML = '';
    if (os === 'windows' && winExe) {
      var left = el('div', 'rec-left');
      var recIc = el('div', 'rec-ic');
      recIc.appendChild(svgIcon('i-windows'));
      left.appendChild(recIc);
      var txt = el('div', 'rec-text');
      txt.appendChild(el('span', 'rec-label', 'Recommended for your Windows PC'));
      txt.appendChild(el('span', 'rec-title', 'OpenCluely V2 Installer (' + fmtBytes(winExe.size) + ')'));
      txt.appendChild(el('span', 'rec-file', winExe.name));
      left.appendChild(txt);
      var cta = el('a', 'btn btn-solid');
      cta.href = winExe.browser_download_url;
      cta.setAttribute('download', '');
      cta.appendChild(svgIcon('i-download'));
      cta.appendChild(document.createTextNode(' Download V2 (.exe)'));
      recWrap.appendChild(left);
      recWrap.appendChild(cta);
      recWrap.classList.remove('hidden');
    } else if (os !== 'windows') {
      var leftOs = el('div', 'rec-left');
      var icOs = el('div', 'rec-ic');
      icOs.appendChild(svgIcon(os === 'macos' ? 'i-apple' : 'i-linux'));
      leftOs.appendChild(icOs);
      var txtOs = el('div', 'rec-text');
      txtOs.appendChild(el('span', 'rec-label', 'Platform notice (' + (os === 'macos' ? 'macOS' : 'Linux') + ')'));
      txtOs.appendChild(el('span', 'rec-title', 'OpenCluely V2 targets Windows 10/11'));
      txtOs.appendChild(el('span', 'rec-file', 'Cross-platform macOS & Linux builds live in the legacy v1 archive branch.'));
      leftOs.appendChild(txtOs);
      var v1Btn = el('a', 'btn btn-line');
      v1Btn.href = 'https://github.com/' + REPO + '/tree/v1';
      v1Btn.target = '_blank';
      v1Btn.rel = 'noopener noreferrer';
      v1Btn.appendChild(svgIcon('i-github'));
      v1Btn.appendChild(document.createTextNode(' View v1 Archive'));
      recWrap.appendChild(leftOs);
      recWrap.appendChild(v1Btn);
      recWrap.classList.remove('hidden');
    }

    grid.innerHTML = '';
    PLATFORMS.forEach(function (p) {
      var card = el('div', 'platform');
      var head = el('div', 'platform-head');
      head.appendChild(svgIcon(p.icon));
      head.appendChild(el('h4', '', p.label));
      card.appendChild(head);
      card.appendChild(el('p', 'pnote', p.note));

      var links = el('div', 'dl-links');
      var matches = assets.filter(function (a) { return p.match((a.name || '').toLowerCase()); });
      if (!matches.length) {
        links.appendChild(el('span', 'asset empty', 'Check GitHub Releases for latest V2 builds'));
      } else {
        matches.forEach(function (a) {
          var row = el('a', 'asset');
          row.href = a.browser_download_url;
          row.setAttribute('download', '');
          row.appendChild(svgIcon('i-download'));
          var meta = el('span', 'meta');
          meta.appendChild(el('span', 'fname', a.name));
          if (a.size) meta.appendChild(el('span', 'fsize', fmtBytes(a.size)));
          row.appendChild(meta);
          row.appendChild(svgIcon('i-arrow', 'go'));
          links.appendChild(row);
        });
      }
      card.appendChild(links);
      grid.appendChild(card);
    });

    /* Add legacy v1 archive card beside V2 cards */
    var v1Card = el('div', 'platform');
    var v1Head = el('div', 'platform-head');
    v1Head.appendChild(svgIcon('i-linux'));
    v1Head.appendChild(el('h4', '', 'macOS & Linux (Legacy v1)'));
    v1Card.appendChild(v1Head);
    v1Card.appendChild(el('p', 'pnote', 'Looking for the earlier Electron edition for macOS or Linux? Maintained cleanly on the v1 branch.'));
    var v1Links = el('div', 'dl-links');
    var v1Row = el('a', 'asset');
    v1Row.href = 'https://github.com/' + REPO + '/tree/v1';
    v1Row.target = '_blank';
    v1Row.rel = 'noopener noreferrer';
    v1Row.appendChild(svgIcon('i-github'));
    var v1Meta = el('span', 'meta');
    v1Meta.appendChild(el('span', 'fname', 'TechyCSR/OpenCluely (branch: v1)'));
    v1Meta.appendChild(el('span', 'fsize', 'Electron v1 archive for macOS & Linux'));
    v1Row.appendChild(v1Meta);
    v1Row.appendChild(svgIcon('i-arrow', 'go'));
    v1Links.appendChild(v1Row);
    v1Card.appendChild(v1Links);
    grid.appendChild(v1Card);

    loading.classList.add('hidden');
    grid.classList.remove('hidden');
    foot.classList.remove('hidden');
  }

  getJSON('https://api.github.com/repos/' + REPO + '/releases/latest', 'latest_rel')
    .then(renderRelease)
    .catch(function () {
      return getJSON('https://api.github.com/repos/' + REPO + '/releases?per_page=1', 'list_rel')
        .then(function (list) {
          if (Array.isArray(list) && list.length) renderRelease(list[0]);
          else throw new Error('empty');
        });
    })
    .catch(function () {
      document.getElementById('dl-loading').classList.add('hidden');
      document.getElementById('dl-error').classList.remove('hidden');
    });
})();
