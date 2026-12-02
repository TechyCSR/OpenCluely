/* OpenCluely V2 - Interactive client script */
(function () {
  var REPO = 'TechyCSR/OpenCluely';
  var CACHE_PREFIX = 'oc_v2_cache_';
  var CACHE_TTL = 10 * 60 * 1000;

  /* ---------- Utilities ---------- */
  function fmtNum(n) {
    if (n == null || isNaN(n)) return '--';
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
  function copyText(text) {
    if (navigator.clipboard && navigator.clipboard.writeText) {
      return navigator.clipboard.writeText(text).catch(function () {});
    }
    var ta = document.createElement('textarea');
    ta.value = text;
    ta.style.position = 'fixed';
    ta.style.opacity = '0';
    document.body.appendChild(ta);
    ta.select();
    try { document.execCommand('copy'); } catch (_) {}
    document.body.removeChild(ta);
    return Promise.resolve();
  }

  /* ---------- Cinematic Page Loader (OpenCluely letter sequence -> large white V2) ---------- */
  var loader = document.getElementById('page-loader');
  var loaderWord = document.getElementById('loader-word');
  var loaderV2 = document.getElementById('loader-v2');
  if (loader) {
    var loaderTimers = [];
    var dismissLoader = function () {
      loaderTimers.forEach(clearTimeout);
      loader.classList.add('done');
    };

    if (window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches) {
      dismissLoader();
    } else {
      var runLoaderSequence = function () {
        loaderTimers.push(setTimeout(function () {
          if (loaderWord) loaderWord.classList.add('fade-out');
        }, 900));
        loaderTimers.push(setTimeout(function () {
          if (loaderV2) loaderV2.classList.add('show');
        }, 1150));
        loaderTimers.push(setTimeout(function () {
          if (loaderV2) loaderV2.classList.add('exit');
        }, 1680));
        loaderTimers.push(setTimeout(function () {
          loader.classList.add('done');
        }, 1880));
      };

      if (document.readyState === 'loading') {
        document.addEventListener('DOMContentLoaded', runLoaderSequence, { once: true });
      } else {
        runLoaderSequence();
      }
      loader.addEventListener('click', dismissLoader, { once: true });
      document.addEventListener('keydown', function onKey(e) {
        if (e.key === 'Escape') {
          dismissLoader();
          document.removeEventListener('keydown', onKey);
        }
      });
      loaderTimers.push(setTimeout(dismissLoader, 2600));
    }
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

  /* ---------- Smooth Navbar (scroll state, active section, responsive drawer) ---------- */
  var nav = document.getElementById('nav');
  if (nav) {
    var onScroll = function () {
      nav.classList.toggle('scrolled', window.scrollY > 14);
    };
    onScroll();
    window.addEventListener('scroll', onScroll, { passive: true });
  }

  var menuBtn = document.getElementById('menu-btn');
  var drawer = document.getElementById('mobile-drawer');
  function setDrawer(open) {
    if (!menuBtn || !drawer) return;
    drawer.classList.toggle('open', open);
    drawer.setAttribute('aria-hidden', open ? 'false' : 'true');
    menuBtn.setAttribute('aria-expanded', open ? 'true' : 'false');
    var use = menuBtn.querySelector('use');
    if (use) use.setAttribute('href', open ? '#i-close' : '#i-menu');
  }
  if (menuBtn && drawer) {
    menuBtn.addEventListener('click', function (e) {
      e.stopPropagation();
      setDrawer(!drawer.classList.contains('open'));
    });
    drawer.querySelectorAll('a').forEach(function (a) {
      a.addEventListener('click', function () { setDrawer(false); });
    });
    document.addEventListener('click', function (e) {
      if (drawer.classList.contains('open') && nav && !nav.contains(e.target)) setDrawer(false);
    });
    document.addEventListener('keydown', function (e) {
      if (e.key === 'Escape' && drawer.classList.contains('open')) setDrawer(false);
    });
  }

  /* Active section highlight in navbar */
  var navLinks = Array.prototype.slice.call(document.querySelectorAll('.nav-links a[href^="#"]'));
  if ('IntersectionObserver' in window && navLinks.length) {
    var secObserver = new IntersectionObserver(function (entries) {
      entries.forEach(function (entry) {
        if (!entry.isIntersecting) return;
        var id = '#' + entry.target.id;
        navLinks.forEach(function (link) {
          link.classList.toggle('active', link.getAttribute('href') === id);
        });
      });
    }, { rootMargin: '-40% 0px -50% 0px' });
    navLinks.forEach(function (link) {
      var target = document.querySelector(link.getAttribute('href'));
      if (target) secObserver.observe(target);
    });
  }

  /* ---------- Scroll reveal ---------- */
  var reveals = document.querySelectorAll('.reveal');
  if ('IntersectionObserver' in window) {
    var io = new IntersectionObserver(function (entries) {
      entries.forEach(function (e) {
        if (e.isIntersecting) { e.target.classList.add('in'); io.unobserve(e.target); }
      });
    }, { threshold: 0.08 });
    reveals.forEach(function (r) { io.observe(r); });
  } else {
    reveals.forEach(function (r) { r.classList.add('in'); });
  }

  /* ---------- Bento card cursor spotlight ---------- */
  if (window.matchMedia && window.matchMedia('(pointer: fine)').matches) {
    document.querySelectorAll('.spotlight').forEach(function (card) {
      card.addEventListener('mousemove', function (e) {
        var r = card.getBoundingClientRect();
        card.style.setProperty('--mx', (e.clientX - r.left) + 'px');
        card.style.setProperty('--my', (e.clientY - r.top) + 'px');
      });
    });
  }

  /* ---------- Subtle 3D tilt (desktop fine pointers only) ---------- */
  var tilt = document.getElementById('tilt');
  if (tilt && window.matchMedia && window.matchMedia('(pointer: fine)').matches && !window.matchMedia('(prefers-reduced-motion: reduce)').matches) {
    var stage = tilt.parentElement;
    stage.addEventListener('mousemove', function (e) {
      var rect = stage.getBoundingClientRect();
      var x = (e.clientX - rect.left) / rect.width - 0.5;
      var y = (e.clientY - rect.top) / rect.height - 0.5;
      tilt.style.transform = 'rotateY(' + (x * 7) + 'deg) rotateX(' + (-y * 5) + 'deg)';
    });
    stage.addEventListener('mouseleave', function () {
      tilt.style.transform = 'rotateY(0deg) rotateX(0deg)';
    });
  }

  /* ---------- Interactive Hero HUD Sandbox ---------- */
  var SCENES = [
    {
      pill: 'Coding',
      provider: 'Gemini Flash',
      ask: '"Build an LRU cache with fast get and put."',
      reply: 'Use a Map because JavaScript keeps keys in order. Move any key you read to the end, and drop the oldest key when full.',
      chip: 'Saved in Chat 1',
      file: 'lru_cache.js',
      wave: false,
      tokens: [
        { cls: 'tok-k', t: 'class ' }, { cls: 'tok-t', t: 'LRUCache' }, { t: ' {\n' },
        { cls: 'tok-k', t: '  constructor' }, { t: '(cap) {\n' },
        { t: '    this.cap = cap;\n' },
        { t: '    this.map = ' }, { cls: 'tok-k', t: 'new ' }, { cls: 'tok-t', t: 'Map' }, { t: '();\n  }\n' },
        { cls: 'tok-k', t: '  get' }, { t: '(key) {\n' },
        { cls: 'tok-k', t: '    if ' }, { t: '(!this.map.has(key)) ' }, { cls: 'tok-k', t: 'return ' }, { cls: 'tok-n', t: '-1' }, { t: ';\n' },
        { t: '    const v = this.map.get(key);\n' },
        { t: '    this.map.delete(key);\n' },
        { t: '    this.map.set(key, v);\n' },
        { cls: 'tok-k', t: '    return ' }, { t: 'v;\n  }\n}' }
      ]
    },
    {
      pill: 'Voice Call',
      provider: 'Offline Whisper',
      ask: 'Interviewer: "Why does Java HashMap resize at 0.75?"',
      reply: '0.75 is the sweet spot between space and collisions. Wait too long and chains get slow; resize too early and you waste RAM.',
      chip: 'Live call audio',
      file: 'talking_points.txt',
      wave: true,
      tokens: [
        { cls: 'tok-k', t: '1. ' }, { t: 'Prevents bucket collisions.\n' },
        { cls: 'tok-k', t: '2. ' }, { t: 'Keeps lookup close to ' }, { cls: 'tok-n', t: 'O(1)' }, { t: '.\n' },
        { cls: 'tok-k', t: '3. ' }, { t: 'Rehashes at ' }, { cls: 'tok-n', t: '12/16' }, { t: ' slots.\n' },
        { cls: 'tok-k', t: '4. ' }, { t: 'Doubles table capacity each resize.' }
      ]
    },
    {
      pill: 'Screen Snip',
      provider: 'Groq Llama 3',
      ask: 'Snip: "Two Sum - return indices summing to target."',
      reply: 'Store seen numbers in a hash map while looping once. Check if (target - num) already exists to finish in one pass.',
      chip: 'Snip read in 18ms',
      file: 'two_sum.py',
      wave: false,
      tokens: [
        { cls: 'tok-k', t: 'def ' }, { cls: 'tok-t', t: 'two_sum' }, { t: '(nums, target):\n' },
        { t: '  seen = {}\n' },
        { cls: 'tok-k', t: '  for ' }, { t: 'i, n ' }, { cls: 'tok-k', t: 'in ' }, { cls: 'tok-t', t: 'enumerate' }, { t: '(nums):\n' },
        { t: '    need = target - n\n' },
        { cls: 'tok-k', t: '    if ' }, { t: 'need ' }, { cls: 'tok-k', t: 'in ' }, { t: 'seen:\n' },
        { cls: 'tok-k', t: '      return ' }, { t: '[seen[need], i]\n' },
        { t: '    seen[n] = i' }
      ]
    }
  ];

  var typeTarget = document.getElementById('type-code');
  var sceneIdx = 0;
  var typeTimer = null;
  var caret = el('span', 'caret');
  var reducedMotion = window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches;

  function plainSceneCode(scene) {
    return scene.tokens.map(function (tok) { return tok.t; }).join('');
  }

  function renderScene(index, instant) {
    if (!typeTarget) return;
    sceneIdx = (index + SCENES.length) % SCENES.length;
    var s = SCENES[sceneIdx];

    if (typeTimer) { clearTimeout(typeTimer); typeTimer = null; }
    document.querySelectorAll('.scene-tab').forEach(function (b) {
      b.classList.toggle('active', Number(b.getAttribute('data-scene')) === sceneIdx);
    });

    var pillMode = document.getElementById('pill-mode');
    var hudProvider = document.getElementById('hud-provider');
    var hudAsk = document.getElementById('hud-ask');
    var hudReply = document.getElementById('hud-reply');
    var hudChip = document.getElementById('hud-chip');
    var hudFname = document.getElementById('hud-fname');
    var hudWave = document.getElementById('hud-wave');

    if (pillMode) pillMode.textContent = s.pill;
    if (hudProvider) hudProvider.textContent = s.provider;
    if (hudAsk) hudAsk.textContent = s.ask;
    if (hudReply) hudReply.textContent = s.reply;
    if (hudChip) hudChip.textContent = s.chip;
    if (hudFname) hudFname.textContent = s.file;
    if (hudWave) hudWave.classList.toggle('hidden', !s.wave);

    typeTarget.innerHTML = '';
    typeTarget.appendChild(caret);

    if (instant || reducedMotion) {
      s.tokens.forEach(function (tok) {
        typeTarget.insertBefore(tok.cls ? el('span', tok.cls, tok.t) : document.createTextNode(tok.t), caret);
      });
      return;
    }

    var flat = [];
    s.tokens.forEach(function (tok) {
      for (var i = 0; i < tok.t.length; i++) flat.push({ ch: tok.t[i], cls: tok.cls || '' });
    });
    var pos = 0;
    function step() {
      if (pos < flat.length) {
        var c = flat[pos++];
        var prev = caret.previousSibling;
        if (prev && prev.nodeType === 1 && prev.className === c.cls && c.cls) {
          prev.textContent += c.ch;
        } else if (c.cls) {
          typeTarget.insertBefore(el('span', c.cls, c.ch), caret);
        } else {
          typeTarget.insertBefore(document.createTextNode(c.ch), caret);
        }
        typeTimer = setTimeout(step, c.ch === '\n' ? 45 : 16);
      }
    }
    step();
  }

  if (typeTarget) {
    renderScene(0, false);
    document.querySelectorAll('.scene-tab').forEach(function (btn) {
      btn.addEventListener('click', function () {
        renderScene(Number(btn.getAttribute('data-scene')) || 0, false);
      });
    });
    var prevBtn = document.getElementById('scene-prev');
    var nextBtn = document.getElementById('scene-next');
    if (prevBtn) prevBtn.addEventListener('click', function () { renderScene(sceneIdx - 1, false); });
    if (nextBtn) nextBtn.addEventListener('click', function () { renderScene(sceneIdx + 1, false); });

    var demoCopy = document.getElementById('demo-copy');
    if (demoCopy) {
      demoCopy.addEventListener('click', function () {
        copyText(plainSceneCode(SCENES[sceneIdx])).then(function () {
          demoCopy.textContent = 'Copied!';
          demoCopy.classList.add('done');
          setTimeout(function () {
            demoCopy.textContent = 'Copy';
            demoCopy.classList.remove('done');
          }, 1400);
        });
      });
    }

    var demoType = document.getElementById('demo-type');
    if (demoType) {
      demoType.addEventListener('click', function () {
        demoType.textContent = 'Typing...';
        renderScene(sceneIdx, false);
        setTimeout(function () { demoType.textContent = 'Type'; }, 1600);
      });
    }
  }

  /* Interactive Stealth Check toggle ("Preview Zoom View") */
  var stealthToggle = document.getElementById('stealth-toggle');
  var stealthLabel = document.getElementById('stealth-toggle-label');
  if (stealthToggle && tilt) {
    stealthToggle.addEventListener('click', function () {
      var on = tilt.classList.toggle('hidden-on-call');
      stealthToggle.classList.toggle('call-view', on);
      if (stealthLabel) stealthLabel.textContent = on ? 'Back to Your View' : 'Preview Zoom View';
    });
  }

  /* ---------- Interactive Hotkey Explorer ---------- */
  var hotkeyGrid = document.getElementById('hotkey-grid');
  var hotkeyTip = document.getElementById('hotkey-tip');
  if (hotkeyGrid && hotkeyTip) {
    hotkeyGrid.querySelectorAll('.hotkey-card').forEach(function (card) {
      card.addEventListener('click', function () {
        hotkeyGrid.querySelectorAll('.hotkey-card').forEach(function (c) { c.classList.remove('active'); });
        card.classList.add('active');
        hotkeyTip.textContent = card.getAttribute('data-tip') || '';
      });
    });
  }

  /* ---------- Terminal Copy Buttons ---------- */
  document.querySelectorAll('.copy-btn').forEach(function (btn) {
    btn.addEventListener('click', function () {
      var val = btn.getAttribute('data-copy') || '';
      copyText(val).then(function () {
        btn.textContent = 'Copied!';
        setTimeout(function () { btn.textContent = 'Copy'; }, 1400);
      });
    });
  });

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
      note: 'OpenCluely V2 native installer (~6 MB). Fast install, zero extra setup needed.',
      match: function (n) { return n.endsWith('.exe') && n.indexOf('blockmap') === -1; }
    },
    {
      id: 'checksums',
      label: 'SHA-256 Checksums',
      icon: 'i-shield',
      note: 'Verify your download matches the official GitHub build using PowerShell Get-FileHash.',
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
    tag.appendChild(document.createTextNode(' ' + (rel.tag_name || 'v2.0.1') + ' '));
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
      txtOs.appendChild(el('span', 'rec-label', 'Heads up (' + (os === 'macos' ? 'macOS' : 'Linux') + ')'));
      txtOs.appendChild(el('span', 'rec-title', 'OpenCluely V2 is built for Windows 10/11'));
      txtOs.appendChild(el('span', 'rec-file', 'Looking for macOS or Linux? Our earlier Electron v1 build lives on the v1 branch.'));
      leftOs.appendChild(txtOs);
      var v1Btn = el('a', 'btn btn-line');
      v1Btn.href = 'https://github.com/' + REPO + '/tree/v1';
      v1Btn.target = '_blank';
      v1Btn.rel = 'noopener noreferrer';
      v1Btn.appendChild(svgIcon('i-github'));
      v1Btn.appendChild(document.createTextNode(' Open v1 Archive'));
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

    var v1Card = el('div', 'platform');
    var v1Head = el('div', 'platform-head');
    v1Head.appendChild(svgIcon('i-linux'));
    v1Head.appendChild(el('h4', '', 'macOS & Linux (v1 Archive)'));
    v1Card.appendChild(v1Head);
    v1Card.appendChild(el('p', 'pnote', 'Need the earlier Mac or Linux build? Everything from v1 stays preserved on the v1 branch.'));
    var v1Links = el('div', 'dl-links');
    var v1Row = el('a', 'asset');
    v1Row.href = 'https://github.com/' + REPO + '/tree/v1';
    v1Row.target = '_blank';
    v1Row.rel = 'noopener noreferrer';
    v1Row.appendChild(svgIcon('i-github'));
    var v1Meta = el('span', 'meta');
    v1Meta.appendChild(el('span', 'fname', 'TechyCSR/OpenCluely (branch: v1)'));
    v1Meta.appendChild(el('span', 'fsize', 'Older Electron edition for Mac & Linux'));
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
