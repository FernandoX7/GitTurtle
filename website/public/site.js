// Progressive enhancement: all install commands, screenshots, and captions remain
// readable and selectable without JS. Zero tracking, autoplay, or network requests.
(() => {
'use strict';

const SVG_NS = 'http://www.w3.org/2000/svg';
const canCopy = window.isSecureContext && typeof navigator.clipboard?.writeText === 'function';

function createCopyIcon(kind) {
  const svg = document.createElementNS(SVG_NS, 'svg');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('width', '14');
  svg.setAttribute('height', '14');
  svg.setAttribute('aria-hidden', 'true');
  if (kind === 'check') {
    const path = document.createElementNS(SVG_NS, 'path');
    path.setAttribute('d', 'M5 13l4 4L19 7');
    svg.append(path);
  } else {
    const rect = document.createElementNS(SVG_NS, 'rect');
    rect.setAttribute('x', '9');
    rect.setAttribute('y', '9');
    rect.setAttribute('width', '11');
    rect.setAttribute('height', '11');
    rect.setAttribute('rx', '2');
    const path = document.createElementNS(SVG_NS, 'path');
    path.setAttribute('d', 'M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1');
    svg.append(rect, path);
  }
  return svg;
}

function detectOsPanel() {
  const ua = (navigator.userAgent || '').toLowerCase();
  const platform = (navigator.userAgentData?.platform || navigator.platform || '').toLowerCase();
  if (/\b(arch(?:linux)?|omarchy|manjaro|endeavouros|cachyos)\b/.test(ua)) return 'panel-os-arch';
  if (/\b(ubuntu|debian|pop(?:!_|-|_)?os)\b/.test(ua)) return 'panel-os-ubuntu';
  if ((platform.includes('linux') || ua.includes('linux')) && !ua.includes('android')) return 'panel-os-ubuntu';
  return 'panel-os-macos';
}

function initTablist(root, tablistSelector, defaultPanelId = null, onSelect = null) {
  const tablist = root.querySelector(tablistSelector);
  if (!tablist) return;
  const tabs = [...tablist.querySelectorAll('button[data-panel]')];
  const panels = tabs.map(tab => document.getElementById(tab.dataset.panel));
  if (!tabs.length || panels.some(panel => !panel)) return;

  tablist.setAttribute('role', 'tablist');
  if (tablist.dataset.tablistLabel) {
    tablist.setAttribute('aria-label', tablist.dataset.tablistLabel);
  }
  tabs.forEach((tab, index) => {
    tab.setAttribute('role', 'tab');
    tab.setAttribute('aria-controls', panels[index].id);
    panels[index].setAttribute('role', 'tabpanel');
    panels[index].setAttribute('aria-labelledby', tab.id);
    panels[index].tabIndex = 0;
  });

  function select(index, focus = false) {
    tabs.forEach((tab, current) => {
      const selected = current === index;
      tab.setAttribute('aria-selected', String(selected));
      tab.tabIndex = selected ? 0 : -1;
      panels[current].hidden = !selected;
    });
    if (focus) tabs[index].focus();
    if (onSelect) onSelect(panels[index]);
  }

  tabs.forEach((tab, index) => {
    tab.addEventListener('click', () => select(index));
    tab.addEventListener('keydown', event => {
      let next;
      if (event.key === 'ArrowRight') next = (index + 1) % tabs.length;
      if (event.key === 'ArrowLeft') next = (index + tabs.length - 1) % tabs.length;
      if (event.key === 'Home') next = 0;
      if (event.key === 'End') next = tabs.length - 1;
      if (next !== undefined) {
        event.preventDefault();
        select(next, true);
      }
    });
  });

  root.dataset.enhanced = 'true';

  function selectLinkedPanel(scroll = false) {
    const index = panels.findIndex(panel => '#' + panel.id === location.hash);
    if (index >= 0) {
      select(index);
      if (scroll) panels[index].scrollIntoView({ block: 'start' });
    }
  }

  const initialIndex = defaultPanelId
    ? Math.max(0, panels.findIndex(panel => panel.id === defaultPanelId))
    : 0;
  select(initialIndex);
  selectLinkedPanel(false);
  window.addEventListener('hashchange', () => selectLinkedPanel(true));
}

for (const dock of document.querySelectorAll('[data-install-dock]')) {
  const scrollUpdaters = [];
  for (const wrap of dock.querySelectorAll('[data-scroll-cue]')) {
    const pre = wrap.querySelector('.dock-pre-multi');
    if (!pre) continue;
    function updateScrollCue() {
      if (pre.clientHeight === 0) return;
      const atBottom = pre.scrollTop + pre.clientHeight >= pre.scrollHeight - 2;
      wrap.classList.toggle('is-at-bottom', atBottom);
    }
    pre.addEventListener('scroll', updateScrollCue, { passive: true });
    scrollUpdaters.push(updateScrollCue);
  }
  const updateAllScrollCues = () => scrollUpdaters.forEach(fn => fn());

  initTablist(dock, '.dock-tabs', detectOsPanel(), updateAllScrollCues);
  if (scrollUpdaters.length) {
    window.addEventListener('resize', updateAllScrollCues, { passive: true });
    document.fonts?.ready?.then(updateAllScrollCues);
  }

  for (const expandBtn of dock.querySelectorAll('button[data-expand-target]')) {
    const pre = document.getElementById(expandBtn.dataset.expandTarget);
    const cmd = expandBtn.closest('.dock-cmd-multi');
    if (!pre || !cmd) {
      expandBtn.hidden = true;
      continue;
    }
    const hintText = cmd.querySelector('[data-scroll-hint-text]');
    const lineCount = pre.textContent.replace(/\n$/, '').split('\n').length;
    const defaultHint = canCopy
      ? (hintText ? hintText.textContent : `${lineCount} lines · scroll or copy`)
      : `${lineCount} lines · scroll to read`;
    if (hintText && !canCopy) hintText.textContent = defaultHint;
    const defaultLabel = expandBtn.textContent.trim() || 'Show all';
    const defaultAria = expandBtn.getAttribute('aria-label') || defaultLabel;

    expandBtn.addEventListener('click', () => {
      const expanded = !cmd.classList.contains('is-expanded');
      cmd.classList.toggle('is-expanded', expanded);
      expandBtn.setAttribute('aria-expanded', String(expanded));
      expandBtn.textContent = expanded ? 'Show less' : defaultLabel;
      expandBtn.setAttribute('aria-label', expanded ? 'Show less' : defaultAria);
      if (hintText) {
        hintText.textContent = expanded ? `All ${lineCount} lines shown` : defaultHint;
      }
      if (!expanded) pre.scrollTop = 0;
      updateAllScrollCues();
    });
  }

  for (const button of dock.querySelectorAll('button[data-copy-target]')) {
    if (!canCopy) {
      button.hidden = true;
      continue;
    }
    const target = document.getElementById(button.dataset.copyTarget);
    if (!target) {
      button.hidden = true;
      continue;
    }
    const idleEl = button.querySelector('.dock-copy-idle');
    const doneEl = button.querySelector('.dock-copy-done');
    const textEl = button.querySelector('.dock-copy-text');
    const statusEl = button.parentElement?.querySelector('[data-copy-status]') || null;
    const defaultLabel = (button.dataset.copyLabel || textEl?.textContent || 'Copy').trim();
    const defaultAria = button.getAttribute('aria-label') || defaultLabel;
    let resetTimer = null;
    let statusTimer = null;

    function announceStatus(message) {
      if (!statusEl) return;
      if (statusTimer !== null) {
        clearTimeout(statusTimer);
        statusTimer = null;
      }
      if (statusEl.textContent === message) {
        statusEl.textContent = '';
        statusTimer = setTimeout(() => {
          statusTimer = null;
          statusEl.textContent = message;
        }, 20);
      } else {
        statusEl.textContent = message;
      }
    }

    function resetButton() {
      resetTimer = null;
      button.classList.remove('is-copied', 'is-copy-error');
      if (idleEl && doneEl) {
        idleEl.removeAttribute('aria-hidden');
        doneEl.setAttribute('aria-hidden', 'true');
      } else {
        const currentSvg = button.querySelector('svg');
        if (currentSvg) currentSvg.replaceWith(createCopyIcon('copy'));
      }
      if (textEl) textEl.textContent = defaultLabel;
      button.setAttribute('aria-label', defaultAria);
      if (statusEl) statusEl.textContent = '';
    }

    button.addEventListener('click', async () => {
      try {
        await navigator.clipboard.writeText(target.textContent.replace(/\n$/, ''));
        if (resetTimer !== null) clearTimeout(resetTimer);
        button.classList.remove('is-copy-error');
        button.classList.add('is-copied');
        if (idleEl && doneEl) {
          idleEl.setAttribute('aria-hidden', 'true');
          doneEl.removeAttribute('aria-hidden');
        } else {
          const currentSvg = button.querySelector('svg');
          if (currentSvg) currentSvg.replaceWith(createCopyIcon('check'));
          if (textEl) textEl.textContent = 'Copied';
        }
        button.setAttribute('aria-label', 'Copied to clipboard');
        announceStatus('Copied to clipboard.');
        resetTimer = setTimeout(resetButton, 2000);
      } catch {
        if (resetTimer !== null) clearTimeout(resetTimer);
        button.classList.remove('is-copied');
        button.classList.add('is-copy-error');
        if (idleEl && doneEl) {
          idleEl.removeAttribute('aria-hidden');
          doneEl.setAttribute('aria-hidden', 'true');
        } else {
          const currentSvg = button.querySelector('svg');
          if (currentSvg) currentSvg.replaceWith(createCopyIcon('copy'));
        }
        if (textEl) textEl.textContent = 'Select to copy';
        button.setAttribute('aria-label', 'Select to copy — clipboard unavailable; command selected');
        try {
          const range = document.createRange();
          range.selectNodeContents(target);
          const selection = window.getSelection();
          if (selection) {
            selection.removeAllRanges();
            selection.addRange(range);
          }
        } catch {
          // Ignore selection errors on restricted environments.
        }
        announceStatus('Clipboard unavailable. Command selected; copy it manually.');
        resetTimer = setTimeout(resetButton, 2500);
      }
    });
  }
}

for (const walkthrough of document.querySelectorAll('[data-walkthrough]')) {
  initTablist(walkthrough, '.tour-tabs');
}

// Keep the original image URL available to browsers without modal dialogs and to
// anyone opening the link in a new tab. The high-resolution image loads on demand.
const screenshotLinks = document.querySelectorAll('a[data-screenshot]');
if (screenshotLinks.length && typeof window.HTMLDialogElement?.prototype.showModal === 'function') {
  const dialog = document.createElement('dialog');
  dialog.className = 'image-viewer';
  dialog.setAttribute('aria-labelledby', 'viewer-title');
  dialog.innerHTML = `
    <header class="viewer-toolbar">
      <h2 id="viewer-title"></h2>
      <button type="button" class="viewer-scale">Actual size</button>
      <button type="button" class="viewer-close" aria-label="Close image viewer" autofocus>
        <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true"><path d="m6 6 12 12M18 6 6 18"/></svg>
      </button>
    </header>
    <div class="viewer-viewport" role="region" aria-label="Screenshot">
      <img alt="">
      <p class="viewer-error" role="status" hidden>Couldn’t load this screenshot. <a>Open the image file</a></p>
    </div>`;
  document.body.append(dialog);

  const title = dialog.querySelector('h2');
  const scale = dialog.querySelector('.viewer-scale');
  const close = dialog.querySelector('.viewer-close');
  const viewport = dialog.querySelector('.viewer-viewport');
  const photo = viewport.querySelector('img');
  const error = viewport.querySelector('.viewer-error');
  let opener;

  function setActualSize(actual, x = 0.5, y = 0.5) {
    dialog.classList.toggle('actual-size', actual);
    scale.textContent = actual ? 'Fit to window' : 'Actual size';
    scale.setAttribute('aria-pressed', String(actual));
    viewport.tabIndex = actual ? 0 : -1;
    if (actual) {
      viewport.scrollLeft = photo.clientWidth * x - viewport.clientWidth / 2;
      viewport.scrollTop = photo.clientHeight * y - viewport.clientHeight / 2;
    } else {
      viewport.scrollTo(0, 0);
    }
  }

  for (const link of screenshotLinks) {
    link.setAttribute('aria-haspopup', 'dialog');
    link.addEventListener('click', event => {
      if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
      event.preventDefault();
      opener = link;
      const thumbnail = link.querySelector('img');
      title.textContent = link.dataset.screenshot;
      photo.alt = thumbnail.alt;
      photo.width = Number(thumbnail.getAttribute('width'));
      photo.height = Number(thumbnail.getAttribute('height'));
      photo.hidden = false;
      photo.src = link.href;
      error.hidden = true;
      error.querySelector('a').href = link.href;
      scale.hidden = false;
      setActualSize(false);
      link.focus({ preventScroll: true });
      dialog.showModal();
    });
  }

  // Keep all controls reachable under macOS keyboard navigation preferences.
  dialog.addEventListener('keydown', event => {
    if (event.key !== 'Tab') return;
    const controls = [...dialog.querySelectorAll('button, a[href], [tabindex="0"]')]
      .filter(control => control.getClientRects().length);
    const index = controls.indexOf(document.activeElement);
    const next = event.shiftKey
      ? (index <= 0 ? controls.length - 1 : index - 1)
      : (index + 1) % controls.length;
    event.preventDefault();
    controls[next].focus({ preventScroll: true });
  });
  close.addEventListener('click', () => dialog.close());
  dialog.addEventListener('close', () => opener.focus({ preventScroll: true }));
  // Only dismiss a click that also began on the backdrop, so a pan ending
  // outside the frame never closes the viewer.
  let pressedBackdrop = false;
  dialog.addEventListener('pointerdown', event => { pressedBackdrop = event.target === dialog; });
  dialog.addEventListener('click', event => {
    if (pressedBackdrop && event.target === dialog) dialog.close();
    pressedBackdrop = false;
  });

  scale.addEventListener('click', () => {
    const actual = !dialog.classList.contains('actual-size');
    setActualSize(actual);
    if (actual) viewport.focus({ preventScroll: true });
  });
  photo.addEventListener('click', event => {
    const bounds = photo.getBoundingClientRect();
    setActualSize(!dialog.classList.contains('actual-size'),
      (event.clientX - bounds.left) / bounds.width, (event.clientY - bounds.top) / bounds.height);
  });
  photo.addEventListener('error', () => {
    setActualSize(false);
    photo.hidden = true;
    error.hidden = false;
    scale.hidden = true;
  });
}
})();
