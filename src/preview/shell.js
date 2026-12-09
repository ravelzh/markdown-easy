let prevHtml = [];

window.__patch = function (lines, htmls) {
  const root = document.getElementById('document');
  for (let i = 0; i < htmls.length; i++) {
    let wrapper = root.children[i];
    if (!wrapper) {
      wrapper = document.createElement('div');
      wrapper.className = 'md-block';
      wrapper.dataset.line = lines[i];
      wrapper.innerHTML = htmls[i];
      root.appendChild(wrapper);
    } else {
      if (prevHtml[i] !== htmls[i]) {
        wrapper.innerHTML = htmls[i];
      }
      if (wrapper.dataset.line != lines[i]) {
        wrapper.dataset.line = lines[i];
      }
    }
  }
  while (root.children.length > htmls.length) {
    root.lastElementChild.remove();
  }
  prevHtml = htmls;
  reportTopLine();
};

let scrollTick = false;
function reportTopLine() {
  const blocks = document.getElementById('document').children;
  if (!blocks.length) { document.title = '1'; return; }
  const probeY = window.scrollY + 32;
  let line = blocks[0].dataset.line || '1';
  for (let i = 0; i < blocks.length; i++) {
    if (blocks[i].offsetTop <= probeY) {
      line = blocks[i].dataset.line || line;
    } else {
      break;
    }
  }
  document.title = String(line);
}
window.addEventListener('scroll', function () {
  if (scrollTick) return;
  scrollTick = true;
  requestAnimationFrame(function () {
    scrollTick = false;
    reportTopLine();
  });
}, { passive: true });

window.__setStyle = function (css) {
  document.getElementById('style').textContent = css;
};

window.__setFullWidth = function (enabled) {
  document.body.classList.toggle('full-width', !!enabled);
};

window.__scrollToLine = function (targetLine, fractionFallback) {
  const maxScroll = Math.max(0, document.documentElement.scrollHeight - window.innerHeight);
  if (maxScroll <= 0) return;
  if (fractionFallback <= 0.002) { window.scrollTo(0, 0); return; }
  if (fractionFallback >= 0.998) { window.scrollTo(0, maxScroll); return; }

  const blocks = document.getElementById('document').children;
  if (!blocks.length) {
    window.scrollTo(0, maxScroll * fractionFallback);
    return;
  }

  let prev = blocks[0];
  let prevLine = Number(prev.dataset.line || 1);
  if (targetLine <= prevLine) {
    window.scrollTo(0, Math.max(0, prev.offsetTop - 24));
    return;
  }

  for (let i = 1; i < blocks.length; i++) {
    const cur = blocks[i];
    const curLine = Number(cur.dataset.line || prevLine);
    if (curLine >= targetLine) {
      const span = Math.max(1, curLine - prevLine);
      const t = Math.min(1, Math.max(0, (targetLine - prevLine) / span));
      const y = prev.offsetTop + t * (cur.offsetTop - prev.offsetTop) - 24;
      window.scrollTo(0, Math.min(maxScroll, Math.max(0, y)));
      return;
    }
    prev = cur;
    prevLine = curLine;
  }

  const tailOffset = prev.offsetTop + prev.offsetHeight * 0.5 - 24;
  window.scrollTo(0, Math.min(maxScroll, Math.max(0, tailOffset)));
};

window.__scrollToId = function (id) {
  const target = document.getElementById(id);
  if (!target) return;
  target.scrollIntoView({ behavior: 'smooth', block: 'start' });
  target.classList.remove('heading-flash');
  void target.offsetWidth;
  target.classList.add('heading-flash');
};

function copyToClipboard(text) {
  if (navigator.clipboard && navigator.clipboard.writeText) {
    return navigator.clipboard.writeText(text).catch(() => fallbackCopy(text));
  }
  return Promise.resolve(fallbackCopy(text));
}

function fallbackCopy(text) {
  const area = document.createElement('textarea');
  area.value = text;
  area.style.position = 'fixed';
  area.style.opacity = '0';
  document.body.appendChild(area);
  area.focus();
  area.select();
  try { document.execCommand('copy'); } catch (_) {}
  area.remove();
}

document.addEventListener('click', function (ev) {
  const copyBtn = ev.target.closest('.copy-btn');
  if (copyBtn) {
    ev.preventDefault();
    const code = copyBtn.closest('.code-block')?.querySelector('code');
    if (!code) return;
    copyToClipboard(code.innerText).then(() => {
      const orig = copyBtn.textContent;
      copyBtn.textContent = '✓ Kopiert';
      copyBtn.classList.add('copied');
      setTimeout(() => {
        copyBtn.textContent = orig;
        copyBtn.classList.remove('copied');
      }, 1600);
    });
    return;
  }

  const link = ev.target.closest('a');
  if (!link) return;
  const rawHref = link.getAttribute('href') || '';
  if (rawHref.startsWith('#') && rawHref.length > 1) {
    ev.preventDefault();
    const id = decodeURIComponent(rawHref.slice(1));
    window.__scrollToId(id);
  }
});
